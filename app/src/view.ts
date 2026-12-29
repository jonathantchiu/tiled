import type { Bridge, Hello } from './bridge.ts'
import { chatPane, type Frame, type Pane } from './chat.ts'
import { button, el } from './dom.ts'
import { calm, headerDrag } from './drag.ts'
import { edge } from './edge.ts'
import { genie } from './genie.ts'
import { fit, LEFT, MOST_CHATS, pull, RIGHT, roomForOne } from './layout.ts'
import { closeMenus, menu, type Choice } from './menus.ts'
import { MUSE } from './models.ts'
import { dot, titleOf } from './sessions.ts'
import { settingsPage } from './settings.ts'
import { sidePane } from './side.ts'
import { saved, sidebar } from './sidebar.ts'
import { startPage } from './start.ts'
import { changed, explain, problemOf } from './state.ts'
import { tooWide } from './text.ts'
import type { Look } from './theme.ts'
import type { Mode, Session } from './types.ts'

/** One of up to three places beside each other. */
interface Column {
  /** null is the start page. There is only one, so it is in one column at most. */
  pane: Pane | null
  weight: number
}

/** How long a click waits, because a second one means something else. */
const DOUBLE = 230

export function page(root: HTMLElement, bridge: Bridge, hello: Hello, look: Look): void {
  const { home } = hello
  const short = (dir: string) => (dir === home ? 'whole Mac' : dir.startsWith(home + '/') ? '~' + dir.slice(home.length) : dir)
  const base = (dir: string) => dir.split('/').pop() || dir

  /** Every chat that was opened or started. They go on working while they are not on screen. */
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

  /* ---- parts of the window ---- */
  const start = startPage(bridge, home, short, { begin: (...all) => void begin(...all), close: closePane, say })
  const nav = sidebar({
    open,
    fresh(dir) {
      if (dir !== undefined) start.choose(dir)
      fresh()
    },
    more,
    settings: toggleSettings,
    retry: () => void loadSessions(),
    short, home,
  })
  const side = sidePane(bridge, look.now(), say, toggleSide)
  const app = el('div', 'app')
  root.replaceChildren(bar, app, toast)

  /* ---- columns ---- */
  let columns: Column[] = [{ pane: null, weight: 1 }]
  let active = columns[0]!
  /** A chat is moving into or out of its row. */
  let moving = false
  const lines: HTMLElement[] = []
  const elementOf = (c: Column) => c.pane?.element ?? start.element
  const idOf = (pane: Pane | null) => (pane ? ([...panes].find(([, p]) => p === pane)?.[0] ?? null) : null)
  const columnOf = (pane: Pane | null) => columns.find(c => c.pane === pane)

  function line(): HTMLElement {
    const two = () => {
      const i = lines.indexOf(e)
      const [a, b] = [columns[i]!, columns[i + 1]!].map(c => elementOf(c).offsetWidth) as [number, number]
      return { i, a, width: a + b, weights: columns.map(c => c.weight) }
    }
    const move = ({ i, a, width, weights }: ReturnType<typeof two>, by: number) => {
      pull(weights, i, (a + by) / width, width).forEach((w, n) => columns[n] && (columns[n].weight = w))
      weigh()
    }
    const e = edge('Resize chats', {
      grab: () => {
        const from = two()
        return dx => move(from, dx)
      },
      step: by => move(two(), by),
      reset: () => {
        const t = two()
        move(t, t.width / 2 - t.a)
      },
    })
    return e
  }
  const weigh = () => columns.forEach(c => (elementOf(c).style.flexGrow = String(c.weight)))

  /**
   * Puts the columns in their places. The order is only a style, because an element
   * that really moves loses its focus and its scroll position.
   */
  function arrange() {
    while (lines.length < columns.length - 1) {
      const e = line()
      lines.push(e)
      app.append(e)
    }
    lines.splice(columns.length - 1).forEach(e => e.remove())
    columns.forEach((c, i) => (elementOf(c).style.order = String(10 + 2 * i)))
    lines.forEach((e, i) => (e.style.order = String(11 + 2 * i)))
    weigh()
    app.classList.toggle('many', columns.length > 1)
    // Two chats need the space. The pane comes back when one is left, unless the person closed it.
    if (columns.length > 1 && !want.shut) [want.shut, want.auto] = [true, true]
    else if (columns.length < 2 && want.shut && want.auto) [want.shut, want.auto] = [false, false]
    size()
  }
  function activate(column: Column, focus = true) {
    active = column
    for (const c of columns) {
      c.pane?.activate(c === active)
      if (!c.pane) start.element.classList.toggle('on', c === active)
    }
    if (focus) (column.pane ?? start).focus()
    redraw()
  }
  /** Shows something else in a column. */
  function put(column: Column, pane: Pane | null) {
    const old = elementOf(column)
    column.pane?.hidden()
    column.pane?.activate(false)
    column.pane = pane
    old.replaceWith(elementOf(column))
    arrange()
    pane?.shown()
    activate(column)
  }
  function show(pane: Pane | null) {
    closeMenus()
    const there = columnOf(pane)
    if (there) activate(there)
    else put(active, pane)
  }
  const fresh = () => void (!moving && show(null))

  async function beside(pane: Pane | null) {
    if (moving) return
    closeMenus()
    const there = columnOf(pane)
    if (there) return activate(there)
    if (columns.length === 1 && !active.pane && start.isEmpty()) put(active, pane)
    else {
      if (columns.length >= MOST_CHATS) return say('Three chats is the most that fits. Close or minimize one first.')
      if (!roomForOne(app.clientWidth, look.now().gap, columns.length)) return say('The window is too narrow for another chat.')
      const column = { pane, weight: columns.reduce((sum, c) => sum + c.weight, 0) / columns.length }
      columns = [...columns, column]
      app.append(elementOf(column))
      arrange()
      pane?.shown()
      activate(column)
    }
    const row = pane && nav.row(idOf(pane) ?? '')
    if (!row) return
    moving = true
    await genie(pane.element, row, root, true).finally(() => (moving = false))
    if (active.pane === pane) pane.focus() // it could not get the focus while it was hidden
  }

  /** Takes a column away. The last one becomes the start page. */
  async function drop(column: Column) {
    if (columns.length === 1) {
      elementOf(column).style.visibility = ''
      return column.pane ? put(column, null) : undefined
    }
    const e = elementOf(column)
    if (!calm()) {
      // The others grow into the space first.
      e.style.visibility = 'hidden'
      e.classList.add('leaving')
      e.style.flexGrow = '0.0001'
      await new Promise(r => setTimeout(r, 115))
      e.classList.remove('leaving')
    }
    const i = columns.indexOf(column)
    column.pane?.hidden()
    column.pane?.activate(false)
    e.remove()
    e.style.visibility = ''
    columns = columns.filter(c => c !== column)
    arrange()
    activate(active === column ? columns[Math.max(0, i - 1)]! : active)
  }
  async function leave(column: Column | undefined, minimize: boolean) {
    if (moving || !column) return
    closeMenus()
    moving = true
    try {
      const row = minimize && column.pane ? nav.row(idOf(column.pane) ?? '') : null
      if (row) await genie(elementOf(column), row, root, false)
      if (columns.includes(column)) await drop(column)
    } finally {
      moving = false
    }
  }
  function closePane(element: HTMLElement) {
    void leave(columns.find(c => elementOf(c) === element), false)
  }
  headerDrag(app, {
    panes: () => columns.map(elementOf),
    dividers: () => lines,
    reorder(from, to) {
      const next = [...columns]
      next.splice(to, 0, ...next.splice(from, 1))
      columns = next
      arrange()
    },
    minimize: i => void leave(columns[i], true),
  })
  for (const type of ['pointerdown', 'focusin'] as const) {
    app.addEventListener(type, e => {
      const column = columns.find(c => elementOf(c).contains(e.target as Node))
      if (column && column !== active) activate(column, false)
    })
  }

  /* ---- sizes ---- */
  const WIDTHS = 'widths'
  const want = saved(WIDTHS, v => {
    const old = (v ?? {}) as { left?: unknown; right?: unknown; shut?: unknown }
    const number = (n: unknown, usual: number) => (typeof n === 'number' ? n : usual)
    return { left: number(old.left, LEFT.usual), right: number(old.right, RIGHT.usual), shut: old.shut === true, auto: false }
  })
  let now = { left: 0, right: 0, shut: true }
  function size() {
    const { gap } = look.now()
    // The start page has no files beside it.
    const none = !sideOf.shown
    now = fit({ total: app.clientWidth + (none ? RIGHT.strip + gap : 0), gap, chats: columns.length, left: want.left, right: want.right, shut: want.shut || none })
    nav.element.style.width = now.left + 'px'
    side.element.style.width = now.right + 'px'
    side.element.hidden = rightEdge.hidden = none
    side.fold(now.shut || none)
    leftEdge.setAttribute('aria-valuenow', String(now.left))
    rightEdge.setAttribute('aria-valuenow', String(now.right))
  }
  function choose(change: Partial<typeof want>) {
    Object.assign(want, change)
    size()
    localStorage.setItem(WIDTHS, JSON.stringify({ left: want.left, right: want.right, shut: want.shut && !want.auto }))
  }
  function toggleSide() {
    if (!now.shut) return choose({ shut: true, auto: false })
    choose({ shut: false, auto: false })
    if (now.shut) say('The window is too narrow for files beside the chats.')
  }
  const pullSide = (width: number) => choose(width < RIGHT.foldsAt ? { shut: true, auto: false } : { shut: false, auto: false, right: Math.max(RIGHT.least, Math.min(RIGHT.most, width)) })
  const pullNav = (width: number) => choose({ left: Math.max(LEFT.least, Math.min(LEFT.most, width)) })
  const leftEdge = edge('Sidebar width', {
    grab: () => {
      const from = now.left
      return dx => pullNav(from + dx)
    },
    step: by => pullNav(now.left + by),
    reset: () => pullNav(LEFT.usual),
  })
  const rightEdge = edge('Width of files and terminal', {
    grab: () => {
      const from = now.right
      return dx => pullSide(from - dx)
    },
    step: by => (now.shut ? by < 0 && pullSide(RIGHT.least) : pullSide(now.right === RIGHT.least && by > 0 ? 0 : now.right - by)),
    reset: () => pullSide(RIGHT.usual),
  })
  leftEdge.style.order = '1'
  rightEdge.style.order = '98'
  side.element.style.order = '99'
  /** What the files and the terminal belong to: the chat that was active last, while one is on screen. */
  const sideOf: { shown: Pane | null; dir?: string | null; changes?: unknown } = { shown: null }
  function follow() {
    const pane = active.pane ?? (columnOf(sideOf.shown) && sideOf.shown) ?? columns.find(c => c.pane)?.pane ?? null
    const had = !!sideOf.shown
    sideOf.shown = pane
    if (pane) {
      const { dir } = pane.state()
      const changes = changed(pane.state())
      if (dir !== sideOf.dir || changes !== sideOf.changes) {
        Object.assign(sideOf, { dir, changes })
        side.show({ dir, name: dir ? short(dir) : 'just chat', changes })
      }
    }
    if (had !== !!pane) size()
  }

  function redraw() {
    follow()
    nav.draw({
      sessions,
      current: idOf(active.pane),
      shown: columns.flatMap(c => idOf(c.pane) ?? []),
      dot: id => {
        const chat = panes.get(id)
        return chat ? dot(chat.state()) : null
      },
      note: list === 'loading' ? 'loading' : list === 'ready' ? '' : list.failed,
      failed: typeof list === 'object',
    })
    const rate = active.pane?.state().speed
    speed.textContent = rate ? `${rate.toFixed(1)} tok/s` : ''
  }

  const update = (session: string, change: Partial<Session>) => {
    sessions = sessions.map(s => (s.id === session ? { ...s, ...change } : s))
    start.sessions(sessions)
    redraw()
  }
  const frame: Frame = {
    bridge, say, short, home,
    wide: dir => tooWide(dir, home),
    title: session => sessions.find(s => s.id === session)?.title,
    changed: redraw,
    sent: session => update(session, { used: Date.now() }),
    moved: (session, dir) => update(session, { dir }),
    close: closePane,
  }

  /* ---- sessions ---- */
  async function loadSessions() {
    list = 'loading'
    redraw()
    try {
      const all = await bridge.sessions()
      // One may have been started while the list was on its way.
      sessions = [...sessions.filter(s => !all.some(o => o.id === s.id)), ...all]
      list = 'ready'
      start.sessions(sessions)
    } catch (e) {
      list = { failed: 'The sessions could not be loaded. ' + explain(problemOf(e), '').text }
    }
    redraw()
  }

  /** The chat of a session. It starts to load when nobody asked for it before. */
  function chatOf(id: string): Pane | null {
    const known = panes.get(id)
    if (known) return known
    const s = sessions.find(s => s.id === id)
    if (!s) return null
    const chat = chatPane({ title: s.title, dir: s.dir, model: MUSE, level: 'high' }, frame)
    panes.set(id, chat)
    void chat.load(id)
    return chat
  }
  let clicked: { id: string; timer: number } | null = null
  function open(id: string, how: 'click' | 'here' | 'beside') {
    const twice = how === 'click' && clicked?.id === id
    clearTimeout(clicked?.timer)
    clicked = null
    const chat = chatOf(id)
    if (!chat || moving) return
    if (how === 'beside' || twice) void beside(chat)
    else if (how === 'here' || columnOf(chat)) show(chat)
    else {
      const timer = window.setTimeout(() => {
        clicked = null
        if (!moving) show(chat)
      }, DOUBLE)
      clicked = { id, timer }
    }
  }

  async function begin(text: string, skill: string | null, dir: string | null, choice: Choice, mode: Mode) {
    const title = titleOf(text) || `/${skill}`
    const chat = chatPane({ title, dir, ...choice }, frame)
    chat.dispatch({ type: 'sent', text, ...(skill && { skill }) })
    put(columnOf(null) ?? active, chat)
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
      start.failed([text, chat.draft()].filter(t => t.trim()).join('\n'), skill, why)
      const column = columnOf(chat)
      if (!column) say(why)
      else if (columnOf(null)) await drop(column)
      else put(column, null)
      return
    }
    const session = chat.session()!
    // When this fails, the chat asks first and shows it.
    if (dir && mode !== 'ask') await bridge.setMode(session, mode).catch(e => say(explain(problemOf(e), '').text))
    await chat.deliver(text, skill)
  }

  /** Rename, open on the right, delete. */
  function more(id: string, from: HTMLElement) {
    const s = sessions.find(s => s.id === id)
    if (!s) return
    const at = from.getBoundingClientRect()
    const pop = menu(root, from, 'at',
      button('it', 'rename', rename),
      button('it', 'open on the right', () => open(id, 'beside')),
      button('it', 'delete', confirm))
    if (!pop) return
    const place = () => {
      pop.style.left = at.left + 'px'
      pop.style.top = Math.max(8, Math.min(at.bottom + 4, innerHeight - pop.offsetHeight - 8)) + 'px'
    }
    place()

    function rename() {
      const input = el('input', 'path')
      input.value = s!.title
      input.setAttribute('aria-label', 'Name')
      const save = async () => {
        const title = input.value.trim()
        if (!title) return
        closeMenus()
        try {
          await bridge.rename(id, title)
          panes.get(id)?.rename(title)
          update(id, { title })
        } catch (e) {
          say(explain(problemOf(e), '').text)
        }
      }
      input.onkeydown = e => {
        if (e.key === 'Enter' && !e.isComposing) void save()
      }
      pop!.replaceChildren(input, el('div', 'row', button('y', 'save', () => void save()), button('', 'cancel', closeMenus)))
      place()
      input.select()
    }
    function confirm() {
      const keep = button('', 'keep', closeMenus)
      pop!.replaceChildren(el('p', '', 'Delete this chat and its undo for good? The files in its folder stay.'), el('div', 'row', button('n', 'delete', () => void remove()), keep))
      place()
      keep.focus()
    }
    async function remove() {
      closeMenus()
      try {
        await bridge.remove(id)
      } catch (e) {
        return say(explain(problemOf(e), '').text)
      }
      const chat = panes.get(id)
      panes.delete(id)
      sessions = sessions.filter(s => s.id !== id)
      start.sessions(sessions)
      const column = chat && columnOf(chat)
      if (column) await drop(column)
      redraw()
    }
  }

  /* ---- settings ---- */
  let settings: ReturnType<typeof settingsPage> | null = null
  function toggleSettings() {
    closeMenus()
    if (settings?.element.isConnected) return settings.element.remove()
    settings ??= settingsPage(bridge, look, say, toggleSettings)
    root.append(settings.element)
    void settings.check()
    settings.element.querySelector('button')?.focus({ preventScroll: true })
  }
  look.onChange(theme => {
    side.paint(theme)
    size()
  })

  /* ---- keeping it current ---- */
  bridge.onEvent((session, event) => {
    panes.get(session)?.dispatch(event)
    if (event.type === 'toolDone' || event.type === 'undoReady') side.refresh()
  })
  bridge.onShow(session => open(session, 'here'))
  addEventListener('pointerdown', e => {
    if (!(e.target as Element).closest('.pop, [data-menu]')) closeMenus()
  })
  addEventListener('keydown', e => {
    if (e.key === 'Escape') {
      const inSettings = settings?.element.contains(document.activeElement)
      if (inSettings) toggleSettings()
      else if (!(e.target instanceof HTMLTextAreaElement)) closeMenus() // a message box closes its own list
    }
    const key = e.metaKey && !e.altKey && !e.ctrlKey ? (e.shiftKey ? 'shift ' : '') + e.key.toLowerCase() : ''
    const run = { n: fresh, 'shift n': () => void beside(null), w: () => void leave(active, false), ',': toggleSettings }[key]
    if (run) {
      e.preventDefault()
      run()
    } else active.pane?.key(e)
  }, true)
  addEventListener('resize', size)
  addEventListener('focus', () => {
    side.refresh()
    if (settings?.element.isConnected) void settings.check()
  })
  setInterval(() => {
    for (const c of columns) c.pane?.tick()
    showTime()
  }, 1000)
  setInterval(side.refresh, 3000)
  setInterval(() => void showMemory(), 5000)

  app.append(nav.element, leftEdge, start.element, rightEdge, side.element)
  arrange()
  activate(active)
  showTime()
  void showMemory()
  void loadSessions()
}
