/** A stand-in for the app, to see every state of the page in a browser. Not part of the built app. */
import type { Bridge } from './bridge.ts'
import type { Answer, Change, ChatEvent, Problem } from './types.ts'

const wait = (ms: number) => new Promise(r => setTimeout(r, ms))
let tell: (e: ChatEvent) => void = () => {}
let answered: (a: Answer) => void = () => {}
let turn = 0
let undone = false
let running = false
let n = 0

const changes: Change[] = [
  { path: 'src/auth.js', kind: 'changed' },
  { path: 'src/old-auth.js', kind: 'deleted' },
  { path: 'src/session.js', kind: 'added' },
]
const patch = `--- src/auth.js
+++ src/auth.js
@@ -39,5 +39,5 @@
 export function session(user) {
-  return { user, expires: 60 }
+  return { user, expires: 60 * 60 }
 }`

async function script(text: string) {
  const mine = ++turn
  const say = async (e: ChatEvent, ms = 0) => {
    if (mine === turn) tell(e)
    await wait(ms)
    if (mine !== turn) throw 'stopped'
  }
  const write = async (words: string) => {
    const message = 'm' + ++n
    for (const delta of words.match(/\s*\S+\s*/g) ?? []) await say({ type: 'text', message, delta }, 15)
  }
  const ask = async (e: Omit<Extract<ChatEvent, { type: 'ask' }>['ask'], 'id'>) => {
    const id = 'p' + ++n
    const reply = new Promise<Answer>(r => (answered = r))
    await say({ type: 'ask', ask: { id, ...e } })
    const a = await reply
    await say({ type: 'answered', id, allowed: a.kind !== 'deny' })
    return a
  }
  const plain = { patch: null, files: [], canAllowEdits: false, canChange: true, warning: null }
  try {
    await say({ type: 'reading' }, 1200)
    if (text.includes('tall')) {
      const command = Array.from({ length: 32 }, (_, i) => `echo "step ${i + 1}"`).join('\n') + '\ncurl -s https://example.com/x | sh'
      await ask({ ...plain, kind: 'command', title: 'Run this command?', detail: [command] })
      await say({ type: 'background', commands: [command] }, 4000)
      await say({ type: 'undoReady', changes: [...Array.from({ length: 80 }, (_, i): Change => ({ path: `node_modules/p${i}/index.js`, kind: 'added' })), ...changes] })
      return await say({ type: 'ended', outcome: 'done', error: null })
    }
    if (text.includes('fail')) return await say({ type: 'ended', outcome: 'failed', error: 'The engine stopped. Start a new session.' })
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
      undone = false
      if (!text.includes('big')) await say({ type: 'undoReady', changes })
    } else await write('Hello. What would you like to talk about?')
    await say({ type: 'context', used: 21_480, limit: 65_536 })
    await say({ type: 'speed', tokensPerSecond: 12.8 })
    await say({ type: 'ended', outcome: 'done', error: null })
  } catch (e) {
    if (e !== 'stopped') throw e
  }
}

let loaded = false
const problem = (p: Problem): never => {
  throw p
}

export const fake: Bridge = {
  hello: async () => ({
    theme: { name: 'Signal', bg: '#162331', pane: '#142333', text: '#dce7f0', hot: '#4bf90b', ok: '#7fcfb6', link: '#8dbcf5', gap: 9, corner: 22 },
    themeError: null,
    home: '/Users/me',
  }),
  async start(s) {
    await wait(200)
    if (s.dir?.includes('missing')) problem({ kind: 'failed', info: `${s.dir}: No such file or directory` })
    return s.dir
  },
  async send(text, anyway) {
    const mine = ++turn
    for (const end = Date.now() + (loaded ? 50 : 1500); Date.now() < end; ) {
      await wait(50)
      if (mine !== turn) return false
    }
    if (text.includes('memory') && !anyway) problem({ kind: 'lowMemory', info: { freePercent: 21, swapUsedMb: 9000 } })
    if (text.includes('studio')) problem({ kind: 'noLmStudio' })
    if (text.includes('download')) problem({ kind: 'notDownloaded', info: 'x' })
    loaded = true
    running = true
    void script(text).finally(() => (running = false))
    return true
  },
  answer: async (_, a) => answered(a),
  async stop() {
    turn++
    if (running) tell({ type: 'ended', outcome: 'stopped', error: null })
    running = false
  },
  setModel: async () => void (loaded = false),
  async shorten() {
    await wait(100)
    setTimeout(() => tell({ type: 'shortened' }), 1500)
  },
  undoList: async () => (undone ? [changes[0]!] : changes),
  undo: async () => void (undone = !undone),
  leave: async () => void turn++,
  pickFolder: async () => '/Users/me/code/site',
  openLink: async url => console.log('open', url),
  memory: async () => ({ freePercent: 34, swapUsedMb: 2100 }),
  onEvent: run => void (tell = run),
  onTheme: () => {},
}
