import { Channel, invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import type { Theme } from './theme.ts'
import type { Answer, Change, ChatEvent, Level, Listing, Memory, Mode, Notices, Opened, Preview, Session, Skill } from './types.ts'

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
  send(session: string, text: string, skill: string | null, anyway: boolean): Promise<boolean>
  answer(session: string, id: string, answer: Answer): Promise<void>
  stop(session: string): Promise<void>
  setModel(session: string, model: string, level: Level): Promise<void>
  /** What the chat may do without asking. Lasts until the app closes. */
  setMode(session: string, mode: Mode): Promise<void>
  notifications(): Promise<Notices>
  /** Opens the page of System Settings about them. */
  notificationSettings(): Promise<void>
  /** False when it was stopped before it began. */
  shorten(session: string): Promise<boolean>
  undoList(session: string): Promise<Change[]>
  undo(session: string, expected: Change[]): Promise<void>
  /** Gives a chat a new folder, and its tools if it had none. Returns the folder's real location. */
  relocate(session: string, dir: string): Promise<string>
  rename(session: string, title: string): Promise<void>
  /** Deletes a chat and its undo for good. */
  remove(session: string): Promise<void>
  /** Loads a model ahead of the first message, if nothing else needs one. */
  prepare(model: string): Promise<void>
  skills(): Promise<Skill[]>
  saveTheme(theme: Theme): Promise<void>
  /** Paths are relative to the folder. */
  listFiles(dir: string, path: string): Promise<Listing>
  previewFile(dir: string, path: string): Promise<Preview>
  picture(dir: string, path: string): Promise<ArrayBuffer>
  /** False when the file was only shown in Finder, because opening would run it. */
  openFile(dir: string, path: string): Promise<boolean>
  /** Starts the person's shell. `out` gets null when it has ended. */
  openTerminal(dir: string | null, columns: number, rows: number, out: (data: ArrayBuffer | null) => void): Promise<number>
  typeInTerminal(terminal: number, text: string): Promise<void>
  /** The terminal waits when too much is not drawn yet. */
  terminalDrawn(terminal: number, bytes: number): Promise<void>
  resizeTerminal(terminal: number, columns: number, rows: number): Promise<void>
  pickFolder(): Promise<string | null>
  openLink(url: string): Promise<void>
  memory(): Promise<Memory>
  onEvent(run: (session: string, event: ChatEvent) => void): void
  onTheme(run: (theme: Theme, error: string | null) => void): void
  /** The person clicked a notification of this chat. */
  onShow(run: (session: string) => void): void
}

export const app: Bridge = {
  hello: () => invoke('hello'),
  sessions: () => invoke('sessions'),
  start: s => invoke('start', { start: s }),
  open: session => invoke('open', { session }),
  send: (session, text, skill, anyway) => invoke('send', { session, text, skill, anyway }),
  answer: (session, id, answer) => invoke('answer', { session, id, answer }),
  stop: session => invoke('stop', { session }),
  setModel: (session, model, level) => invoke('set_model', { session, model, level }),
  setMode: (session, mode) => invoke('set_mode', { session, mode }),
  notifications: () => invoke('notifications'),
  notificationSettings: () => invoke('notification_settings'),
  shorten: session => invoke('shorten', { session }),
  undoList: session => invoke('undo_list', { session }),
  undo: (session, expected) => invoke('undo', { session, expected }),
  relocate: (session, dir) => invoke('relocate', { session, dir }),
  rename: (session, title) => invoke('rename', { session, title }),
  remove: session => invoke('delete', { session }),
  prepare: model => invoke('prepare', { model }),
  skills: () => invoke('skills'),
  saveTheme: theme => invoke('save_theme', { theme }),
  listFiles: (dir, path) => invoke('list_files', { dir, path }),
  previewFile: (dir, path) => invoke('preview_file', { dir, path }),
  picture: (dir, path) => invoke('picture', { dir, path }),
  openFile: (dir, path) => invoke('open_file', { dir, path }),
  openTerminal(dir, columns, rows, run) {
    const out = new Channel<ArrayBuffer | null>()
    out.onmessage = run
    return invoke('open_terminal', { dir, columns, rows, out })
  },
  typeInTerminal: (terminal, text) => invoke('type_in_terminal', { terminal, text }),
  terminalDrawn: (terminal, bytes) => invoke('terminal_drawn', { terminal, bytes }),
  resizeTerminal: (terminal, columns, rows) => invoke('resize_terminal', { terminal, columns, rows }),
  pickFolder: () => invoke('pick_folder'),
  openLink: url => invoke('open_link', { url }),
  memory: () => invoke('memory'),
  onEvent: run => void listen<[string, ChatEvent]>('chat', e => run(...e.payload)),
  onTheme: run => void listen<[Theme, string | null]>('theme', e => run(...e.payload)),
  onShow: run => void listen<string>('show', e => run(e.payload)),
}
