import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import type { Theme } from './theme.ts'
import type { Answer, Change, ChatEvent, Level, Memory } from './types.ts'

export interface Start {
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
  /** Replaces the current chat. Returns the folder's real location. */
  start(s: Start): Promise<string | null>
  /** Loads the model if needed. False when it was stopped before the message went out. */
  send(text: string, anyway: boolean): Promise<boolean>
  answer(id: string, answer: Answer): Promise<void>
  stop(): Promise<void>
  setModel(model: string, level: Level): Promise<void>
  shorten(): Promise<void>
  undoList(): Promise<Change[]>
  undo(expected: Change[]): Promise<void>
  /** Drops the current chat and stops its reply. */
  leave(): Promise<void>
  pickFolder(): Promise<string | null>
  openLink(url: string): Promise<void>
  memory(): Promise<Memory>
  onEvent(run: (event: ChatEvent) => void): void
  onTheme(run: (theme: Theme, error: string | null) => void): void
}

export const app: Bridge = {
  hello: () => invoke('hello'),
  start: s => invoke('start', { start: s }),
  send: (text, anyway) => invoke('send', { text, anyway }),
  answer: (id, answer) => invoke('answer', { id, answer }),
  stop: () => invoke('stop'),
  setModel: (model, level) => invoke('set_model', { model, level }),
  shorten: () => invoke('shorten'),
  undoList: () => invoke('undo_list'),
  undo: expected => invoke('undo', { expected }),
  leave: () => invoke('leave'),
  pickFolder: () => invoke('pick_folder'),
  openLink: url => invoke('open_link', { url }),
  memory: () => invoke('memory'),
  onEvent: run => void listen<ChatEvent>('chat', e => run(e.payload)),
  onTheme: run => void listen<[Theme, string | null]>('theme', e => run(...e.payload)),
}
