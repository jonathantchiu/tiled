import type { ChatState } from './state.ts'
import type { Session } from './types.ts'

export interface Folder {
  /** null is "just chat". */
  dir: string | null
  name: string
  sessions: Session[]
}

const last = (dir: string, parts: number) => dir.split('/').filter(Boolean).slice(-parts).join('/') || dir

/** Sessions by folder. What was used last comes first, for folders and inside them. */
export function folders(sessions: Session[], home?: string): Folder[] {
  const by = new Map<string | null, Session[]>()
  for (const s of [...sessions].sort((a, b) => b.used - a.used)) by.set(s.dir, [...(by.get(s.dir) ?? []), s])
  const dirs = [...by.keys()].filter(d => d !== null)
  /** As many parts of the path as it takes to tell the folder from the others. */
  const name = (dir: string) => {
    let parts = 1
    while (parts < 20 && dirs.some(d => d !== dir && last(d, parts) === last(dir, parts))) parts++
    return last(dir, parts)
  }
  return [...by].map(([dir, sessions]) => ({ dir, name: dir === null ? 'just chat' : dir === home ? 'whole Mac' : name(dir), sessions }))
}

export type Dot = 'ask' | 'busy' | null

/** What the sidebar shows beside a session. */
export const dot = (state: ChatState): Dot => (state.entries.some(e => e.kind === 'ask') ? 'ask' : state.busy ? 'busy' : null)

/** For a folded folder. */
export const strongest = (dots: Dot[]): Dot => (dots.includes('ask') ? 'ask' : dots.includes('busy') ? 'busy' : null)

/** What a new session is called: the start of its first message. */
export function titleOf(text: string): string {
  const words = text.trim()
  const start = (words.replace(/[.?!]+$/, '') || words).split(/\s+/).slice(0, 12).join(' ')
  return [...start].slice(0, 120).join('') // whole characters, because half of one cannot be saved
}
