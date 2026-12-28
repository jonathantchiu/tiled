/** A stand-in for the app, to see every state of the page in a browser. Not part of the built app. */
import type { Bridge } from './bridge.ts'
import { MUSE, QWEN } from './models.ts'
import type { Answer, Change, ChatEvent, Opened, Past, Problem, Session } from './types.ts'

const wait = (ms: number) => new Promise(r => setTimeout(r, ms))
let tell: (session: string, e: ChatEvent) => void = () => {}
let n = 0

interface Chat extends Session {
  model: string
  past: Past[]
  blocked: Opened['blocked']
  /** Grows with every turn and every stop. */
  turn: number
  running: boolean
  undone: boolean
  answered(a: Answer): void
}

const changes: Change[] = [
  { path: 'src/auth.js', kind: 'changed', later: false },
  { path: 'src/old-auth.js', kind: 'deleted', later: false },
  { path: 'src/session.js', kind: 'added', later: true },
]
const patch = `--- src/auth.js
+++ src/auth.js
@@ -39,5 +39,5 @@
 export function session(user) {
-  return { user, expires: 60 }
+  return { user, expires: 60 * 60 }
 }`

const minutes = (m: number) => Date.now() - m * 60_000
const make = (id: string, title: string, dir: string | null, used: number, model: string, past: Past[] = []): Chat => ({
  id, title, dir, used, model, past, blocked: null, turn: 0, running: false, undone: false, answered: () => {},
})
const you = (text: string): Past => ({ type: 'you', text })
const ai = (text: string): Past => ({ type: 'text', message: 'm' + ++n, text })
const all: Chat[] = [
  make('ses_login', 'fix login bug', '/Users/me/code/site', minutes(1), MUSE.id, [
    you('Login keeps kicking me out after a minute.'),
    { type: 'thinking', text: 'The session may be too short.', seconds: 12 },
    { type: 'tool', id: 't1', name: 'grep', input: { pattern: 'expires', path: '/Users/me/code/site/src' }, ok: true, output: 'src/auth.js:41:  return { user, expires: 60 }' },
    ai('The session ends after 60 seconds.'), { type: 'undo', changes, undone: false },
  ]),
  make('ses_sort', 'sort downloads', '/Users/me/Downloads', minutes(3), MUSE.id, [you('Sort my Downloads folder by type.'), ai('Found 96 images, 71 PDFs and 47 other files.'), { type: 'stopped' }]),
  make('ses_dark', 'add a dark mode to every page of the site, and also to ' + 'the very long '.repeat(11) + 'help page', '/Users/me/code/site', minutes(90), QWEN.id, [you('Add a dark mode.'), { type: 'cutOff' }]),
  make('ses_notes', 'summarize notes', '/Users/me/notes', minutes(200), MUSE.id, Array.from({ length: 60 }, (_, i) => (i % 2 ? ai(`Answer ${i}`) : you(`Question ${i}`)))),
  make('ses_gone', 'old invoices', '/Users/me/old/site', minutes(5000), QWEN.id, [you('Add up the invoices.'), ai('They add up to 1,204.50.'), { type: 'undo', changes, undone: false }]),
  make('ses_chat', 'what is a monad', null, minutes(9000), QWEN.id, [you('What is a monad?'), ai('A way to chain steps.'), { type: 'shortened' }, you('More.'), { type: 'denied' }]),
]
all[4]!.blocked = 'missing'

async function script(chat: Chat, text: string) {
  const mine = ++chat.turn
  chat.running = true
  const say = async (e: ChatEvent, ms = 0) => {
    if (mine === chat.turn) tell(chat.id, e)
    await wait(ms)
    if (mine !== chat.turn) throw 'stopped'
  }
  const write = async (words: string) => {
    const message = 'm' + ++n
    for (const delta of words.match(/\s*\S+\s*/g) ?? []) await say({ type: 'text', message, delta }, 15)
  }
  const ask = async (e: Omit<Extract<ChatEvent, { type: 'ask' }>['ask'], 'id'>) => {
    const id = 'p' + ++n
    const reply = new Promise<Answer>(r => (chat.answered = r))
    await say({ type: 'ask', ask: { id, ...e } })
    const a = await reply
    await say({ type: 'answered', id, allowed: a.kind !== 'deny' })
    return a
  }
  const plain = { patch: null, files: [], canAllowEdits: false, canChange: true, warning: null }
  try {
    await say({ type: 'reading' }, 1200)
    if (text.includes('forever')) for (;;) await say({ type: 'thinking', delta: 'still at it ' }, 400)
    if (text.includes('tall')) {
      const command = Array.from({ length: 32 }, (_, i) => `echo "step ${i + 1}"`).join('\n') + '\ncurl -s https://example.com/x | sh'
      await ask({ ...plain, kind: 'command', title: 'Run this command?', detail: [command] })
      await say({ type: 'background', commands: [command] }, 4000)
      await say({ type: 'undoReady', changes: [...Array.from({ length: 80 }, (_, i): Change => ({ path: `node_modules/p${i}/index.js`, kind: 'added', later: false })), ...changes] })
      return await say({ type: 'ended', outcome: 'done', error: null })
    }
    if (text.includes('fail')) return await say({ type: 'ended', outcome: 'failed', error: 'The engine stopped. Send a message to go on.' })
    for (const w of 'The session value is read as seconds. I should look at the file first.'.split(' ')) await say({ type: 'thinking', delta: w + ' ' }, 60)
    if (text.includes('format')) {
      await write('## Heading\nSome **bold**, *slanted* and `code`.\n\n- first\n- second with [a link](https://example.com/page)\n\n1. one\n2. two\n\n```js\nconst wide = "' + 'x'.repeat(200) + '"\n```\n\n<img src=x onerror=alert(1)>\n\n| a | b |\n|---|---|\n| 1 | 2 |')
    } else if (text.includes('long')) {
      await write(Array.from({ length: 60 }, (_, i) => `Line ${i + 1} of a long reply, to see how scrolling behaves.\n\n`).join(''))
    } else if (!text.includes('chat')) {
      await say({ type: 'toolStarted', id: 't' + ++n, name: 'grep', input: { pattern: 'expires', path: 'src' } }, 300)
      await say({ type: 'toolDone', id: 't' + n, ok: true, output: 'src/auth.js:41:  return { user, expires: 60 }' }, 200)
      await write('The session ends after 60 seconds. I will change that line.')
      if (text.includes('big')) await say({ type: 'undoUnavailable', reason: 'this folder has more than 100,000 files' })
      const edit = await ask({ ...plain, kind: 'edit', title: 'Change src/auth.js?', detail: [], patch, files: ['src/auth.js'], canAllowEdits: true })
      if (edit.kind === 'deny' && !edit.reason) return await say({ type: 'ended', outcome: 'denied', error: null })
      const command = 'npm test -- --grep "login" > results.txt && rm src/old-auth.js'
      const step = 't' + ++n
      await say({ type: 'toolStarted', id: step, name: 'shell', input: { command } })
      const run = await ask({ ...plain, kind: 'command', title: 'Run this command?', detail: [command], warning: 'This can overwrite or delete: results.txt, src/old-auth.js' })
      if (run.kind === 'deny' && !run.reason) return await say({ type: 'ended', outcome: 'denied', error: null })
      await wait(800)
      await say({ type: 'toolDone', id: step, ok: true, output: Array.from({ length: 38 }, (_, i) => `ok ${i + 1}`).join('\n') }, 200)
      await write('Fixed. All 38 tests pass.')
      chat.undone = false
      if (!text.includes('big')) await say({ type: 'undoReady', changes })
    } else await write('Hello. What would you like to talk about?')
    await say({ type: 'context', used: 21_480, limit: 65_536 })
    await say({ type: 'speed', tokensPerSecond: 12.8 })
    await say({ type: 'ended', outcome: 'done', error: null })
  } catch (e) {
    if (e !== 'stopped') throw e
  } finally {
    if (mine === chat.turn) chat.running = false
  }
}

let loaded = ''
const problem = (p: Problem): never => {
  throw p
}
const get = (session: string) => all.find(c => c.id === session) ?? problem({ kind: 'failed', info: 'This chat is not open.' })

export const fake: Bridge = {
  hello: async () => ({
    theme: { name: 'Signal', bg: '#162331', pane: '#142333', text: '#dce7f0', hot: '#4bf90b', ok: '#7fcfb6', link: '#8dbcf5', gap: 9, corner: 22 },
    themeError: null,
    home: '/Users/me',
  }),
  async sessions() {
    await wait(500)
    if (location.hash === '#broken') problem({ kind: 'failed', info: 'The engine did not start.' })
    return location.hash === '#empty' ? [] : all.map(({ id, title, dir, used }) => ({ id, title, dir, used }))
  },
  async start(s) {
    await wait(location.hash === '#slow' ? 1500 : 200)
    if (s.dir?.includes('missing')) problem({ kind: 'failed', info: `${s.dir}: No such file or directory` })
    const chat = make('ses_new' + ++n, s.title, s.dir, Date.now(), s.model)
    all.push(chat)
    return { session: chat.id, dir: s.dir }
  },
  /** One of the saved chats starts working when it is opened, and one asks something. */
  async open(session) {
    const chat = get(session)
    await wait(600)
    if (session === 'ses_login') setTimeout(() => void script(chat, 'forever'), 300)
    if (session === 'ses_sort') setTimeout(() => void script(chat, 'fix'), 300)
    return { dir: chat.dir, model: chat.model, level: 'high', title: chat.title, past: chat.past, context: 9000, limit: 65_536, blocked: chat.blocked }
  },
  async send(session, text, anyway) {
    const chat = get(session)
    const other = all.find(c => c.running && c.model !== chat.model)
    if (other) problem({ kind: 'otherModel', info: { session: other.id, model: other.model } })
    if (text.includes('vanish')) problem({ kind: 'noFolder' })
    const mine = ++chat.turn
    for (const end = Date.now() + (loaded === chat.model ? 50 : 1500); Date.now() < end; ) {
      await wait(50)
      if (mine !== chat.turn) return false
    }
    if (text.includes('memory') && !anyway) problem({ kind: 'lowMemory', info: { freePercent: 21, swapUsedMb: 9000 } })
    if (text.includes('studio')) problem({ kind: 'noLmStudio' })
    if (text.includes('download')) problem({ kind: 'notDownloaded', info: 'x' })
    loaded = chat.model
    void script(chat, text)
    return true
  },
  async answer(session, _, a) {
    if (location.hash === '#slow') {
      await wait(1500)
      problem({ kind: 'failed', info: 'The model could not be loaded.' })
    }
    get(session).answered(a)
  },
  async stop(session) {
    const chat = get(session)
    chat.turn++
    if (chat.running) tell(session, { type: 'ended', outcome: 'stopped', error: null })
    chat.running = false
  },
  setModel: async (session, model) => void (get(session).model = model),
  async shorten(session) {
    const chat = get(session)
    const mine = ++chat.turn
    await wait(1000)
    if (mine !== chat.turn) return false
    setTimeout(() => tell(session, { type: 'shortened' }), 1500)
    return true
  },
  undoList: async session => (get(session).undone ? [changes[0]!] : changes),
  undo: async session => void (get(session).undone = !get(session).undone),
  async relocate(session, dir) {
    await wait(100)
    Object.assign(get(session), { dir, blocked: null })
    return dir
  },
  pickFolder: async () => (location.hash === '#wide' ? '/Users/me' : '/Users/me/code/site'),
  openLink: async url => console.log('open', url),
  memory: async () => ({ freePercent: 34, swapUsedMb: 2100 }),
  onEvent: run => void (tell = run),
  onTheme: () => {},
}
