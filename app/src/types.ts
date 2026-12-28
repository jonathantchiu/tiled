export type Level = 'low' | 'high'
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
  | { type: 'undoReady'; changes: Change[] }
  | { type: 'undoUnavailable'; reason: string }
  | { type: 'context'; used: number; limit: number }
  | { type: 'speed'; tokensPerSecond: number }
  | { type: 'shortened' }
  | { type: 'ended'; outcome: Outcome; error: string | null }

export interface Memory {
  freePercent: number
  swapUsedMb: number
}
/** Matches ModelError in models.rs. */
export type Problem =
  | { kind: 'noLmStudio' }
  | { kind: 'notDownloaded'; info: string }
  | { kind: 'lowMemory'; info: Memory }
  | { kind: 'failed'; info: string }
