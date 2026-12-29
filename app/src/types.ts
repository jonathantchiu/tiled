export type Level = 'low' | 'high'
/** What a chat may do without asking. Matches Mode in chat.rs. */
export type Mode = 'ask' | 'edits' | 'safe' | 'bypass'
/** Whether notifications of this app are shown. Matches Allowed in notices.rs. */
export type Notices = 'unasked' | 'off' | 'brief' | 'lasting'
export type Kind = 'edit' | 'command' | 'outside' | 'secret' | 'web' | 'other'
export interface Ask {
  id: string
  kind: Kind
  title: string
  detail: string[]
  patch: string | null
  files: string[]
  canAllowEdits: boolean
  /** Allowing it could change something. */
  canChange: boolean
  warning: string | null
}
export interface Change {
  path: string
  kind: 'changed' | 'deleted' | 'added'
  /** Changed again after the reply that this list belongs to. */
  later: boolean
}
export type Outcome = 'done' | 'stopped' | 'denied' | 'failed'
export type Answer = { kind: 'allow' } | { kind: 'allowEdits' } | { kind: 'deny'; reason: string | null }

/** What the chat core reports. Matches ChatEvent in chat.rs. */
export type ChatEvent =
  | { type: 'reading' }
  | { type: 'thinking'; delta: string }
  | { type: 'text'; message: string; delta: string }
  | { type: 'toolStarted'; id: string; name: string; input: Record<string, unknown> }
  | { type: 'toolDone'; id: string; ok: boolean; output: string }
  | { type: 'ask'; ask: Ask }
  | { type: 'answered'; id: string; allowed: boolean }
  | { type: 'background'; commands: string[] }
  | { type: 'mode'; mode: Mode }
  | { type: 'undoReady'; changes: Change[] }
  | { type: 'undoUnavailable'; reason: string }
  | { type: 'context'; used: number; limit: number }
  | { type: 'speed'; tokensPerSecond: number }
  | { type: 'shortened' }
  | { type: 'ended'; outcome: Outcome; error: string | null }

/** A saved chat in the sidebar. Without a folder it is "just chat". */
export interface Session {
  id: string
  title: string
  dir: string | null
  /** When the last message was sent, in milliseconds. */
  used: number
}
/** One thing that happened in a saved chat. Matches Past in history.rs. */
export type Past =
  | { type: 'you'; text: string; skill?: string }
  | { type: 'thinking'; text: string; seconds: number }
  | { type: 'text'; message: string; text: string }
  | { type: 'tool'; id: string; name: string; input: Record<string, unknown>; ok: boolean; output: string }
  | { type: 'undo'; changes: Change[]; undone: boolean }
  | { type: 'shortened' }
  | { type: 'stopped' }
  | { type: 'denied' }
  | { type: 'failed'; error: string }
  | { type: 'cutOff' }
/** A reopened chat. Matches Opened in chat.rs. */
export interface Opened {
  dir: string | null
  model: string
  level: Level
  title: string
  past: Past[]
  context: number | null
  limit: number
  /** Its folder must be chosen again before it can go on. */
  blocked: 'missing' | 'moved' | null
}

export interface Memory {
  freePercent: number
  swapUsedMb: number
}
/** Matches ModelError in models.rs. */
export type Problem =
  | { kind: 'noLmStudio' }
  | { kind: 'notDownloaded'; info: string }
  | { kind: 'lowMemory'; info: Memory }
  | { kind: 'otherModel'; info: { session: string; model: string } }
  | { kind: 'noFolder' }
  | { kind: 'failed'; info: string }

export interface Skill {
  name: string
  about: string
  tokens: number
}
export interface Listing {
  items: { name: string; folder: boolean }[]
  /** How many were left out. */
  more: number
}
export type Preview = { kind: 'text'; text: string; cut: boolean } | { kind: 'image' } | { kind: 'other'; bytes: number }
