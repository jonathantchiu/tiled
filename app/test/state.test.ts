import test from 'node:test'
import assert from 'node:assert/strict'
import { answerKey, empty, explain, reduce, type ChatState, type Entry, type PageEvent } from '../src/state.ts'
import type { Ask } from '../src/types.ts'

const ask = (id: string, extra: Partial<Ask> = {}): Ask => ({
  id, kind: 'command', title: 'Run this command?', detail: ['ls'], patch: null, files: [], canAllowEdits: false, canChange: true, warning: null, ...extra,
})
/** Runs events one second apart. */
const run = (...events: PageEvent[]) => events.reduce((s, e, i) => reduce(s, e, 1000 * (i + 1)), empty())
const kinds = (s: ChatState) => s.entries.map(e => e.kind)
const find = <K extends Entry['kind']>(s: ChatState, kind: K) => s.entries.find(e => e.kind === kind) as Extract<Entry, { kind: K }>

test('text is joined by message', () => {
  const s = run(
    { type: 'sent', text: 'hi' }, { type: 'reading' },
    { type: 'text', message: 'm1', delta: 'one ' }, { type: 'text', message: 'm1', delta: 'two' },
    { type: 'text', message: 'm2', delta: 'three' },
  )
  assert.deepEqual(kinds(s), ['you', 'text', 'text'])
  assert.deepEqual(s.entries.filter(e => e.kind === 'text').map(e => e.text), ['one two', 'three'])
})

test('thinking is one entry with its duration', () => {
  const s = run(
    { type: 'sent', text: 'hi' }, { type: 'reading' }, { type: 'thinking', delta: 'a' }, { type: 'thinking', delta: 'b' },
    { type: 'thinking', delta: 'c' }, { type: 'text', message: 'm1', delta: 'x' },
  )
  assert.deepEqual(kinds(s), ['you', 'thinking', 'text'])
  assert.deepEqual([find(s, 'thinking').text, find(s, 'thinking').seconds], ['abc', 3])
})

test('thinking closes at a tool and starts again after it', () => {
  const s = run(
    { type: 'sent', text: 'hi' }, { type: 'thinking', delta: 'a' }, { type: 'toolStarted', id: 't', name: 'read', input: { path: 'a.txt' } },
    { type: 'toolDone', id: 't', ok: true, output: '' }, { type: 'reading' }, { type: 'thinking', delta: 'b' }, { type: 'ended', outcome: 'done', error: null },
  )
  assert.deepEqual(kinds(s), ['you', 'thinking', 'tool', 'thinking'])
  assert.ok(s.entries.every(e => e.kind !== 'thinking' || e.seconds !== null))
})

test('a command keeps its output', () => {
  const s = run(
    { type: 'sent', text: 'hi' }, { type: 'toolStarted', id: 't1', name: 'shell', input: { command: 'ls' } },
    { type: 'toolStarted', id: 't2', name: 'read', input: { path: 'b' } }, { type: 'toolDone', id: 't1', ok: true, output: 'a.txt' },
    { type: 'toolDone', id: 't2', ok: false, output: 'missing' },
  )
  const tools = s.entries.filter(e => e.kind === 'tool')
  assert.deepEqual(tools.map(t => [t.label, t.output, t.ok]), [['$ ls', 'a.txt', true], ['read b', 'missing', false]])
})

test('what is happening is always named', () => {
  let s = run({ type: 'sent', text: 'hi' })
  assert.equal(s.busy?.what, 'loading')
  const step = (e: PageEvent, now: number) => (s = reduce(s, e, now)).busy
  assert.deepEqual(step({ type: 'reading' }, 5000), { what: 'reading', since: 5000 })
  assert.deepEqual(step({ type: 'thinking', delta: 'a' }, 9000), { what: 'thinking', since: 9000 })
  assert.deepEqual(step({ type: 'thinking', delta: 'a' }, 9500), { what: 'thinking', since: 9000 })
  assert.equal(step({ type: 'text', message: 'm', delta: 'a' }, 10000)?.what, 'writing')
  assert.equal(step({ type: 'toolStarted', id: 't', name: 'shell', input: { command: 'ls' } }, 11000)?.what, 'working')
  assert.equal(step({ type: 'ask', ask: ask('p') }, 12000)?.what, 'waiting')
  assert.equal(step({ type: 'answered', id: 'p', allowed: true }, 13000)?.what, 'working')
  assert.equal(step({ type: 'ended', outcome: 'done', error: null }, 14000), null)
})

test('an ask disappears once answered', () => {
  let s = run({ type: 'sent', text: 'hi' }, { type: 'ask', ask: ask('p1') }, { type: 'ask', ask: ask('p2') })
  assert.deepEqual(kinds(s), ['you', 'ask', 'ask'])
  s = reduce(s, { type: 'answered', id: 'p1', allowed: true }, 9000)
  assert.deepEqual(kinds(s), ['you', 'answered', 'ask'])
  assert.equal(s.busy?.what, 'waiting')
  // A late second answer changes nothing.
  assert.deepEqual(reduce(s, { type: 'answered', id: 'p1', allowed: false }, 9500).entries, s.entries)
  // The end of a turn clears whatever is left.
  s = reduce(s, { type: 'ended', outcome: 'stopped', error: null }, 9900)
  assert.ok(!kinds(s).includes('ask'))
})

test('the end says why, unless all went well', () => {
  const note = (outcome: 'done' | 'stopped' | 'denied' | 'failed', error: string | null) =>
    find(run({ type: 'sent', text: 'hi' }, { type: 'ended', outcome, error }), 'note')?.text
  assert.equal(note('done', null), undefined)
  assert.equal(note('stopped', null), 'Stopped.')
  assert.match(note('denied', null)!, /^Denied\./)
  assert.equal(note('failed', 'out of memory'), 'out of memory')
})

test('only the newest undo can be used', () => {
  const changes = [{ path: 'a.txt', kind: 'changed' as const, later: false }]
  let s = run(
    { type: 'sent', text: '1' }, { type: 'undoReady', changes }, { type: 'ended', outcome: 'done', error: null },
    { type: 'sent', text: '2' }, { type: 'undoReady', changes }, { type: 'ended', outcome: 'done', error: null },
  )
  assert.deepEqual(s.entries.filter(e => e.kind === 'undo').map(e => e.stage), ['old', 'offer'])
  const now = [...changes, { path: 'mine.txt', kind: 'added' as const, later: false }]
  s = reduce(s, { type: 'undoList', changes: now }, 1)
  const last = () => s.entries.findLast(e => e.kind === 'undo')!
  assert.deepEqual([last().stage, last().preview], ['confirm', now])
  s = reduce(s, { type: 'undoCancelled' }, 1)
  assert.equal(last().stage, 'offer')
  s = reduce(s, { type: 'undone' }, 1)
  assert.deepEqual([last().stage, last().undone], ['offer', true])
  s = reduce(s, { type: 'undone' }, 1)
  assert.equal(last().undone, false)
})

test('context, speed and shortening are kept', () => {
  let s = run({ type: 'context', used: 4000, limit: 65536 }, { type: 'speed', tokensPerSecond: 12.8 }, { type: 'undoUnavailable', reason: 'too big' })
  assert.deepEqual([s.context, s.speed, s.noUndo], [{ used: 4000, limit: 65536 }, 12.8, 'too big'])
  s = reduce(s, { type: 'shortening' }, 1)
  assert.equal(s.busy?.what, 'shortening')
  s = reduce(s, { type: 'shortened' }, 1)
  assert.equal(s.busy, null)
  assert.match(find(s, 'note').text, /shorten/i)
})

test('the engine shortening a chat by itself does not end the turn', () => {
  const s = run({ type: 'sent', text: 'hi' }, { type: 'reading' }, { type: 'shortened' })
  assert.equal(s.busy?.what, 'reading')
})

test('earlier states are never changed', () => {
  const a = run({ type: 'sent', text: 'hi' }, { type: 'text', message: 'm', delta: 'one' })
  const copy = structuredClone(a)
  reduce(a, { type: 'text', message: 'm', delta: 'two' }, 1)
  reduce(a, { type: 'ended', outcome: 'done', error: null }, 1)
  assert.deepEqual(a, copy)
})

test('a message that could not be sent is taken back', () => {
  const s = run({ type: 'sent', text: 'hi' }, { type: 'unsent' })
  assert.deepEqual([s.entries, s.busy], [[], null])
})

test('y and n answer only when nothing is being typed', () => {
  const ok = { key: 'y', repeat: false, modifier: false, typing: false, boxEmpty: true, waitingMs: 2000, unseen: false }
  assert.equal(answerKey(ok), 'allow')
  assert.equal(answerKey({ ...ok, key: 'n' }), 'deny')
  assert.equal(answerKey({ ...ok, boxEmpty: false }), null)
  assert.equal(answerKey({ ...ok, typing: true }), null) // in another field, such as the reason
  assert.equal(answerKey({ ...ok, waitingMs: null }), null) // nothing to answer
  assert.equal(answerKey({ ...ok, waitingMs: 300 }), null) // probably the start of a word
  assert.equal(answerKey({ ...ok, repeat: true }), null)
  assert.equal(answerKey({ ...ok, modifier: true }), null)
  assert.equal(answerKey({ ...ok, key: 'x' }), null)
  assert.equal(answerKey({ ...ok, unseen: true }), 'more') // part of the request was never on screen
  assert.equal(answerKey({ ...ok, key: 'n', unseen: true }), 'deny')
})

test('problems say what to do', () => {
  assert.match(explain({ kind: 'noLmStudio' }, 'muse 1.5').text, /LM Studio/)
  assert.deepEqual(explain({ kind: 'notDownloaded', info: 'x' }, 'muse 1.5').offer, 'other')
  const low = explain({ kind: 'lowMemory', info: { freePercent: 20, swapUsedMb: 9000 } }, 'muse 1.5')
  assert.match(low.text, /20%/)
  assert.equal(low.offer, 'anyway')
  assert.deepEqual(explain({ kind: 'failed', info: 'boom' }, 'muse 1.5'), { text: 'boom', offer: 'both' })
})

test('a step cut off by the end of a turn stops looking busy', () => {
  const s = run({ type: 'sent', text: 'hi' }, { type: 'toolStarted', id: 't', name: 'shell', input: { command: 'sleep 9' } }, { type: 'ended', outcome: 'stopped', error: null })
  assert.equal(find(s, 'tool').ok, false)
})

test('an undo cannot be started twice', () => {
  const changes = [{ path: 'a.txt', kind: 'changed' as const, later: false }]
  let s = run({ type: 'sent', text: '1' }, { type: 'undoReady', changes }, { type: 'ended', outcome: 'done', error: null }, { type: 'undoList', changes })
  s = reduce(s, { type: 'undoing' }, 1)
  assert.equal(find(s, 'undo').stage, 'busy')
  s = reduce(s, { type: 'undone' }, 1)
  assert.deepEqual([find(s, 'undo').stage, find(s, 'undo').undone], ['offer', true])
})

test('a command in the background keeps the turn open', () => {
  let s = run({ type: 'sent', text: 'build' }, { type: 'text', message: 'm', delta: 'wait' }, { type: 'background', commands: ['make'] })
  assert.equal(s.busy?.what, 'background')
  s = reduce(s, { type: 'reading' }, 9000)
  assert.equal(s.busy?.what, 'reading')
})

test('a turn the engine starts by itself can be stopped', () => {
  const s = run({ type: 'sent', text: 'hi' }, { type: 'undoUnavailable', reason: 'big' }, { type: 'ended', outcome: 'done', error: null }, { type: 'reading' })
  assert.equal(s.busy?.what, 'reading')
})

test('another chat with another model is named', () => {
  const p = { kind: 'otherModel', info: { session: 's', model: 'qwen4-35b-a3b-uncensored-heretic-v3' } } as const
  assert.deepEqual(explain(p, 'muse 1.5', () => 'fix login bug'), { text: '“fix login bug” is working with qwen4. Only one model fits in memory.', offer: 'share' })
  assert.match(explain(p, 'muse 1.5').text, /^Another chat is working/)
})

test('a chat asks first until its mode changes', () => {
  const chat = empty('/x')
  assert.equal(chat.mode, 'ask')
  const free = reduce(chat, { type: 'mode', mode: 'bypass' }, 0)
  assert.equal(free.mode, 'bypass')
  assert.equal(reduce(free, { type: 'ended', outcome: 'done', error: null }, 1).mode, 'bypass')
})
