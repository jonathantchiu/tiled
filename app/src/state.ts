import { modelOf } from './models.ts'
import type { Ask, Change, ChatEvent, Mode, Opened, Past, Problem } from './types.ts'

export type Entry =
  | { kind: 'you'; text: string; skill?: string }
  | { kind: 'text'; message: string; text: string }
  | { kind: 'thinking'; text: string; since: number; seconds: number | null }
  | { kind: 'tool'; id: string; label: string; output: string | null; ok: boolean | null }
  | { kind: 'ask'; ask: Ask; since: number }
  | { kind: 'answered'; ask: Ask; allowed: boolean }
  | { kind: 'undo'; changes: Change[]; stage: 'offer' | 'confirm' | 'busy' | 'old'; preview: Change[]; undone: boolean }
  | { kind: 'note'; text: string; bad: boolean }

export interface Busy {
  what: 'loading' | 'reading' | 'thinking' | 'writing' | 'working' | 'waiting' | 'shortening' | 'background'
  since: number
}

export interface ChatState {
  /** The session's folder, to shorten paths. */
  dir: string | null
  entries: Entry[]
  busy: Busy | null
  context: { used: number; limit: number } | null
  speed: number | null
  /** Why undo is not possible in this turn. */
  noUndo: string | null
  mode: Mode
}

/** Things the person does, next to what the chat core reports. */
export type PageEvent =
  | ChatEvent
  | { type: 'sent'; text: string; skill?: string }
  | { type: 'unsent' }
  | { type: 'shortening' }
  | { type: 'undoList'; changes: Change[] }
  | { type: 'undoCancelled' }
  | { type: 'undoing' }
  | { type: 'undone' }
  | { type: 'problem'; text: string }
  | { type: 'relocated'; dir: string }

export const empty = (dir: string | null = null): ChatState => ({ dir, entries: [], busy: null, context: null, speed: null, noUndo: null, mode: 'ask' })

function label(name: string, input: Record<string, unknown>, dir: string | null): string {
  const text = (key: string) => {
    const value = typeof input[key] === 'string' ? input[key] : ''
    return dir && value.startsWith(dir + '/') ? value.slice(dir.length + 1) : value === dir ? 'this folder' : value
  }
  const path = text('path') || text('filePath')
  if (name === 'shell') return '$ ' + (typeof input.command === 'string' ? input.command : '')
  if (name === 'grep') return `search "${text('pattern')}"${path ? ' in ' + path : ''}`
  if (name === 'glob') return `find ${text('pattern')}${path ? ' in ' + path : ''}`
  if (name === 'webfetch') return 'open ' + text('url')
  return path ? `${name} ${path}` : name
}

const note = (text: string, bad = false): Entry => ({ kind: 'note', text, bad })
const SHORTENED = note('Older messages were shortened to a summary.')
const STOPPED = note('Stopped.')
const DENIED = note('Denied. Send a message to continue.')

const NONE: Change[] = []

/** What the last reply with changes did to the files, unless it was undone. */
export function changed(state: ChatState): Change[] {
  const undo = state.entries.findLast(e => e.kind === 'undo')
  return undo?.kind === 'undo' && !undo.undone && undo.stage !== 'old' ? undo.changes : NONE
}

/** What a reopened chat shows. */
export function fromPast(past: Past[], dir: string | null): Entry[] {
  return past.map((p): Entry => {
    switch (p.type) {
      case 'you':
        return { kind: 'you', text: p.text, ...(p.skill && { skill: p.skill }) }
      case 'thinking':
        return { kind: 'thinking', text: p.text, since: 0, seconds: p.seconds }
      case 'text':
        return { kind: 'text', message: p.message, text: p.text }
      case 'tool':
        return { kind: 'tool', id: p.id, label: label(p.name, p.input, dir), output: p.output, ok: p.ok }
      case 'undo':
        return { kind: 'undo', changes: p.changes, stage: 'offer', preview: [], undone: p.undone }
      case 'shortened':
        return SHORTENED
      case 'stopped':
        return STOPPED
      case 'denied':
        return DENIED
      case 'failed':
        return note(p.error, true)
      case 'cutOff':
        return note('This reply was cut off, because the app or its engine ended.', true)
    }
  })
}

export const reopened = (o: Opened): ChatState => ({
  ...empty(o.dir), entries: fromPast(o.past, o.dir), context: o.context === null ? null : { used: o.context, limit: o.limit },
})

export function reduce(state: ChatState, event: PageEvent, now: number): ChatState {
  const busy = (what: Busy['what']): Busy => (state.busy?.what === what && what !== 'reading' ? state.busy : { what, since: now })
  /** Ends an open thinking entry and adds to the list. */
  const closed = (): Entry[] =>
    state.entries.map(e => (e.kind === 'thinking' && e.seconds === null ? { ...e, seconds: Math.round((now - e.since) / 1000) } : e))
  const last = state.entries.at(-1)
  const editUndo = (change: Partial<Extract<Entry, { kind: 'undo' }>>): ChatState => {
    const at = state.entries.findLastIndex(e => e.kind === 'undo')
    return { ...state, entries: state.entries.map((e, i) => (i === at && e.kind === 'undo' ? { ...e, ...change } : e)) }
  }

  switch (event.type) {
    case 'sent':
      return { ...state, noUndo: null, busy: busy('loading'), entries: [...closed(), { kind: 'you', text: event.text, ...(event.skill && { skill: event.skill }) }] }
    case 'unsent':
      return { ...state, busy: null, entries: last?.kind === 'you' ? state.entries.slice(0, -1) : state.entries }
    case 'reading':
      // Without a busy chat, the engine went on by itself: that is a new turn.
      return { ...state, noUndo: state.busy && state.noUndo, busy: busy('reading'), entries: closed() }
    case 'thinking': {
      const open = last?.kind === 'thinking' && last.seconds === null
      const entry: Entry = open ? { ...last, text: last.text + event.delta } : { kind: 'thinking', text: event.delta, since: now, seconds: null }
      return { ...state, busy: busy('thinking'), entries: [...(open ? state.entries.slice(0, -1) : closed()), entry] }
    }
    case 'text': {
      const at = state.entries.findLastIndex(e => e.kind === 'text' && e.message === event.message)
      const entries = closed()
      const known = entries[at]
      if (known?.kind === 'text') entries[at] = { ...known, text: known.text + event.delta }
      else entries.push({ kind: 'text', message: event.message, text: event.delta })
      return { ...state, busy: busy('writing'), entries }
    }
    case 'toolStarted':
      return {
        ...state, busy: busy('working'),
        entries: [...closed(), { kind: 'tool', id: event.id, label: label(event.name, event.input, state.dir), output: null, ok: null }],
      }
    case 'toolDone':
      return { ...state, entries: state.entries.map(e => (e.kind === 'tool' && e.id === event.id ? { ...e, ok: event.ok, output: event.output } : e)) }
    case 'ask':
      return { ...state, busy: busy('waiting'), entries: [...closed(), { kind: 'ask', ask: event.ask, since: now }] }
    case 'answered': {
      const entries = state.entries.map((e): Entry => (e.kind === 'ask' && e.ask.id === event.id ? { kind: 'answered', ask: e.ask, allowed: event.allowed } : e))
      const more = entries.some(e => e.kind === 'ask')
      return { ...state, entries, busy: state.busy && (more ? state.busy : busy('working')) }
    }
    case 'undoReady': {
      const entries = closed().map((e): Entry => (e.kind === 'undo' ? { ...e, stage: 'old' } : e))
      return { ...state, entries: [...entries, { kind: 'undo', changes: event.changes, stage: 'offer', preview: [], undone: false }] }
    }
    case 'undoList':
      return editUndo({ stage: 'confirm', preview: event.changes })
    case 'undoCancelled':
      return editUndo({ stage: 'offer' })
    case 'undoing':
      return editUndo({ stage: 'busy' })
    case 'undone': {
      const undo = state.entries.findLast(e => e.kind === 'undo')
      return editUndo({ stage: 'offer', undone: undo?.kind === 'undo' && !undo.undone })
    }
    case 'mode':
      return { ...state, mode: event.mode }
    case 'undoUnavailable':
      return { ...state, noUndo: event.reason }
    case 'background':
      return { ...state, busy: busy('background'), entries: closed() }
    case 'context':
      return { ...state, context: { used: event.used, limit: event.limit } }
    case 'speed':
      return { ...state, speed: event.tokensPerSecond }
    case 'shortening':
      return { ...state, busy: busy('shortening') }
    case 'shortened':
      return {
        ...state, busy: state.busy?.what === 'shortening' ? null : state.busy,
        entries: [...closed(), SHORTENED],
      }
    case 'relocated':
      // The copy for undo belongs to the old place.
      return { ...state, dir: event.dir, entries: state.entries.map(e => (e.kind === 'undo' ? { ...e, stage: 'old' } : e)) }
    case 'problem':
      return { ...state, entries: [...state.entries, note(event.text, true)] }
    case 'ended': {
      const entries = closed().map((e): Entry => {
        if (e.kind === 'ask') return { kind: 'answered', ask: e.ask, allowed: false }
        return e.kind === 'tool' && e.ok === null ? { ...e, ok: false } : e
      })
      const last = { done: null, stopped: STOPPED, denied: DENIED, failed: note(event.error ?? 'Something went wrong.', true) }[event.outcome]
      return { ...state, busy: null, entries: last ? [...entries, last] : entries }
    }
  }
}

/** What pressing a key means while a request waits. */
export function answerKey(k: {
  key: string
  repeat: boolean
  modifier: boolean
  /** The focus is in a field other than the message box. */
  typing: boolean
  boxEmpty: boolean
  /** How long the request has been visible, or null when there is none. */
  waitingMs: number | null
  /** Part of the request has never been on screen. */
  unseen: boolean
}): 'allow' | 'deny' | 'more' | null {
  // Right after a request appears, a "y" is more likely the start of a word.
  if (k.waitingMs === null || k.waitingMs < 600 || k.repeat || k.modifier || k.typing || !k.boxEmpty) return null
  return k.key === 'y' ? (k.unseen ? 'more' : 'allow') : k.key === 'n' ? 'deny' : null
}

export const problemOf = (e: unknown): Problem =>
  e && typeof e === 'object' && 'kind' in e ? (e as Problem) : { kind: 'failed', info: e instanceof Error ? e.message : String(e) }

/** A problem in words, with the one thing worth offering next. `title` names another chat. */
export function explain(p: Problem, model: string, title: (session: string) => string | undefined = () => undefined): { text: string; offer: 'retry' | 'other' | 'both' | 'anyway' | 'share' | 'folder' } {
  switch (p.kind) {
    case 'noLmStudio':
      return { text: 'LM Studio is not installed, or was moved. The models run in it. Install it, open it once, then try again.', offer: 'retry' }
    case 'notDownloaded':
      return { text: `${model} is not downloaded. Get it in LM Studio, or use the other model.`, offer: 'other' }
    case 'lowMemory':
      return { text: `Only ${p.info.freePercent}% of memory is free. Loading ${model} now could make the Mac very slow. Closing some apps first helps.`, offer: 'anyway' }
    case 'otherModel': {
      const name = title(p.info.session)
      return { text: `${name ? `“${name}”` : 'Another chat'} is working with ${modelOf(p.info.model).short}. Only one model fits in memory.`, offer: 'share' }
    }
    case 'noFolder':
      return { text: 'The folder of this chat was moved or deleted. You can still read this chat.', offer: 'folder' }
    case 'failed':
      return { text: p.info || 'Something went wrong.', offer: 'both' }
  }
}
