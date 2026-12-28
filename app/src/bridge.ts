import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import type { Theme } from './theme.ts'
import type { Answer, Change, ChatEvent, Level, Memory, Opened, Session } from './types.ts'

export interface Start {
  title: string
  /** null means "just chat". */
  dir: string | null
  model: string
  level: Level
}
export interface Hello {
  theme: Theme
  themeError: string | null
  home: string
}

/** Everything the page can ask of the app. Failures are thrown as a Problem. */
export interface Bridge {
  hello(): Promise<Hello>
  /** The saved chats, the one used last first. */
  sessions(): Promise<Session[]>
  /** Makes a new session. Returns its folder's real location. */
  start(s: Start): Promise<{ session: string; dir: string | null }>
  /** Goes on with a saved chat. Every other method works only for chats that were started or opened. */
  open(session: string): Promise<Opened>
  /** Loads the model if needed. False when it was stopped before the message went out. */
  send(session: string, text: string, anyway: boolean): Promise<boolean>
  answer(session: string, id: string, answer: Answer): Promise<void>
  stop(session: string): Promise<void>
  setModel(session: string, model: string, level: Level): Promise<void>
  /** False when it was stopped before it began. */
  shorten(session: string): Promise<boolean>
  undoList(session: string): Promise<Change[]>
  undo(session: string, expected: Change[]): Promise<void>
  /** Gives a chat a new folder. Returns the folder's real location. */
  relocate(session: string, dir: string): Promise<string>
  pickFolder(): Promise<string | null>
  openLink(url: string): Promise<void>
  memory(): Promise<Memory>
  onEvent(run: (session: string, event: ChatEvent) => void): void
  onTheme(run: (theme: Theme, error: string | null) => void): void
}

export const app: Bridge = {
  hello: () => invoke('hello'),
  sessions: () => invoke('sessions'),
  start: s => invoke('start', { start: s }),
  open: session => invoke('open', { session }),
  send: (session, text, anyway) => invoke('send', { session, text, anyway }),
  answer: (session, id, answer) => invoke('answer', { session, id, answer }),
  stop: session => invoke('stop', { session }),
  setModel: (session, model, level) => invoke('set_model', { session, model, level }),
  shorten: session => invoke('shorten', { session }),
  undoList: session => invoke('undo_list', { session }),
  undo: (session, expected) => invoke('undo', { session, expected }),
  relocate: (session, dir) => invoke('relocate', { session, dir }),
  pickFolder: () => invoke('pick_folder'),
  openLink: url => invoke('open_link', { url }),
  memory: () => invoke('memory'),
  onEvent: run => void listen<[string, ChatEvent]>('chat', e => run(...e.payload)),
  onTheme: run => void listen<[Theme, string | null]>('theme', e => run(...e.payload)),
}
