import type { Bridge, Hello } from './bridge.ts'
import { chatPane, type Frame, type Pane } from './chat.ts'
import { el } from './dom.ts'
import { closeMenus, type Choice } from './menus.ts'
import { MUSE } from './models.ts'
import { dot, titleOf } from './sessions.ts'
import { sidebar } from './sidebar.ts'
import { startPage } from './start.ts'
import { explain, problemOf } from './state.ts'
import { tooWide } from './text.ts'
import type { Session } from './types.ts'

export function page(root: HTMLElement, bridge: Bridge, hello: Hello): void {
  const { home } = hello
  const short = (dir: string) => (dir === home || dir.startsWith(home + '/') ? '~' + dir.slice(home.length) : dir)

  /** Every chat that was opened or started. They go on working while another one is on screen. */
  const panes = new Map<string, Pane>()
  let sessions: Session[] = []
  let list: 'loading' | 'ready' | { failed: string } = 'loading'

  /* ---- top bar and messages ---- */
  const speed = el('span')
  const memory = el('span', 'c-link')
  const time = el('span')
  const bar = el('div', 'bar', el('div', 'chip', speed, memory, time))
  bar.setAttribute('data-tauri-drag-region', '')
  const toast = el('div', 'toast')
  toast.setAttribute('role', 'status')
  toast.hidden = true

  let toastEnd = 0
  function say(text: string) {
    toast.textContent = text
    toast.hidden = false
    clearTimeout(toastEnd)
    toastEnd = window.setTimeout(() => (toast.hidden = true), 3500)
  }
  function showTime() {
    time.textContent = new Date().toLocaleString('en-US', { weekday: 'short', hour: 'numeric', minute: '2-digit' }).replace(',', '')
  }
  async function showMemory() {
    if (document.hidden) return
    const m = await bridge.memory().catch(() => null)
    memory.textContent = m ? `${m.freePercent}% memory free` : ''
  }

  /* ---- what is on screen ---- */
  const start = startPage(bridge, home, short, (text, dir, choice) => void begin(text, dir, choice))
  const side = sidebar({
    open,
    fresh(dir) {
      if (dir !== undefined) start.choose(dir)
      show(null)
    },
    retry: () => void loadSessions(),
    short,
  })
  /** null is the start page. */
  let pane: Pane | null = null
  const app = el('div', 'app', side.element, side.edge, start.element)
  root.replaceChildren(bar, app, toast)

  function show(next: Pane | null) {
    closeMenus()
    if (next !== pane) {
      const old = pane?.element ?? start.element
      pane?.hidden()
      pane = next
      old.replaceWith(pane?.element ?? start.element)
      pane?.shown()
    }
    if (!pane) start.shown()
    redraw()
  }
  function redraw() {
    side.draw({
      sessions,
      current: pane && ([...panes].find(([, p]) => p === pane)?.[0] ?? null),
      dot: id => {
        const chat = panes.get(id)
        return chat ? dot(chat.state()) : null
      },
      note: list === 'loading' ? 'loading' : list === 'ready' ? '' : list.failed,
      failed: typeof list === 'object',
    })
    const now = pane?.state().speed
    speed.textContent = now ? `${now.toFixed(1)} tok/s` : ''
  }

  const update = (session: string, change: Partial<Session>) => {
    sessions = sessions.map(s => (s.id === session ? { ...s, ...change } : s))
    start.sessions(sessions)
    redraw()
  }
  const frame: Frame = {
    bridge, say, short,
    wide: dir => tooWide(dir, home),
    title: session => sessions.find(s => s.id === session)?.title,
    changed: redraw,
    sent: session => update(session, { used: Date.now() }),
    moved: (session, dir) => update(session, { dir }),
  }

  /* ---- sessions ---- */
  async function loadSessions() {
    list = 'loading'
    redraw()
    try {
      const saved = await bridge.sessions()
      // One may have been started while the list was on its way.
      sessions = [...sessions.filter(s => !saved.some(o => o.id === s.id)), ...saved]
      list = 'ready'
      start.sessions(sessions)
    } catch (e) {
      list = { failed: 'The sessions could not be loaded. ' + explain(problemOf(e), '').text }
    }
    redraw()
  }

  function open(id: string) {
    const known = panes.get(id)
    if (known) return show(known)
    const s = sessions.find(s => s.id === id)
    if (!s) return
    const chat = chatPane({ title: s.title, dir: s.dir, model: MUSE, level: 'high' }, frame)
    panes.set(id, chat)
    void chat.load(id)
    show(chat)
  }

  async function begin(text: string, dir: string | null, choice: Choice) {
    const title = titleOf(text)
    const chat = chatPane({ title, dir, ...choice }, frame)
    chat.dispatch({ type: 'sent', text })
    show(chat)
    try {
      const made = await bridge.start({ title, dir, model: choice.model.id, level: choice.level })
      chat.begin(made.session, made.dir)
      panes.set(made.session, chat)
      sessions = [{ id: made.session, title, dir: made.dir, used: Date.now() }, ...sessions]
      if (made.dir) start.used(made.dir)
      start.sessions(sessions)
      redraw()
    } catch (e) {
      const why = explain(problemOf(e), choice.model.name).text
      start.failed([text, chat.draft()].filter(t => t.trim()).join('\n'), why)
      if (pane === chat) show(null)
      else say(why)
      return
    }
    await chat.deliver(text)
  }

  /* ---- keeping it current ---- */
  bridge.onEvent((session, event) => panes.get(session)?.dispatch(event))
  addEventListener('pointerdown', e => {
    if (!(e.target as Element).closest('.pop, .pick')) closeMenus()
  })
  addEventListener('keydown', e => {
    if (e.key === 'Escape') closeMenus()
    if (e.metaKey && !e.shiftKey && !e.altKey && e.key === 'n') {
      e.preventDefault()
      show(null)
    } else pane?.key(e)
  }, true)
  setInterval(() => {
    pane?.tick()
    showTime()
  }, 1000)
  setInterval(() => void showMemory(), 5000)
  showTime()
  void showMemory()
  show(null)
  void loadSessions()
}
