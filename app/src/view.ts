import type { Bridge, Hello } from './bridge.ts'
import { button, el } from './dom.ts'
import { draw, type Actions } from './entries.ts'
import { answerKey, empty, explain, reduce, type ChatState, type Entry, type PageEvent } from './state.ts'
import { clock, tidyFolder, tooWide } from './text.ts'
import type { Level, Problem } from './types.ts'

export const MODELS = [
  { id: 'muse-glimmer-1.5-30b-uncensored', name: 'muse 1.5', short: 'muse', about: 'smarter, about 13 tok/s' },
  { id: 'qwen4-35b-a3b-uncensored-heretic-v3', name: 'qwen4', short: 'qwen4', about: 'faster, about 45 tok/s' },
] as const
const [MUSE, QWEN] = MODELS
type Model = (typeof MODELS)[number]

const RECENT = 'recent-folders'
const problemOf = (e: unknown): Problem =>
  e && typeof e === 'object' && 'kind' in e ? (e as Problem) : { kind: 'failed', info: e instanceof Error ? e.message : String(e) }

export function page(root: HTMLElement, bridge: Bridge, hello: Hello): void {
  const { home } = hello
  const short = (dir: string) => (dir === home || dir.startsWith(home + '/') ? '~' + dir.slice(home.length) : dir)
  const base = (dir: string) => dir.split('/').pop() || dir

  let recent: string[] = []
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(RECENT) ?? '[]')
    if (Array.isArray(saved)) recent = saved.filter(d => typeof d === 'string').slice(0, 4)
  } catch { /* An unreadable list only means no recent folders. */ }
  let folder: string | null = recent[0] ?? null
  let model: Model = folder ? MUSE : QWEN
  let level: Level = folder ? 'high' : 'low'
  /** The person chose a model, so picking a folder no longer changes it. */
  let chosen = false

  let state: ChatState = empty()
  let chat: ReturnType<typeof chatPage> | null = null

  /* ---- top bar and messages ---- */
  const speed = el('span')
  const memory = el('span', 'c-link')
  const time = el('span')
  const chip = el('div', 'chip', speed, memory, time)
  const bar = el('div', 'bar', chip)
  bar.setAttribute('data-tauri-drag-region', '')
  const main = el('main', 'tile chat')
  const toast = el('div', 'toast')
  toast.setAttribute('role', 'status')
  toast.hidden = true
  root.replaceChildren(bar, main, toast)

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

  /* ---- menus ---- */
  function closeMenus() {
    root.querySelectorAll('.pop').forEach(p => p.remove())
    root.querySelectorAll('[aria-expanded=true]').forEach(b => b.setAttribute('aria-expanded', 'false'))
  }
  function menu(host: HTMLElement, from: HTMLElement, side: string, ...content: HTMLElement[]) {
    const wasOpen = from.getAttribute('aria-expanded') === 'true'
    closeMenus()
    if (wasOpen) return
    const p = el('div', 'pop ' + side, ...content)
    host.append(p)
    from.setAttribute('aria-expanded', 'true')
    p.querySelector('button')?.focus({ preventScroll: true })
  }
  function modelPicker(host: HTMLElement): HTMLElement {
    const label = el('span')
    const pick = button('pick', label, () => {
      const item = (on: boolean, text: string, about: string, run: () => void) => {
        const b = button('it' + (on ? ' on' : ''), text, () => {
          closeMenus()
          run()
        })
        b.setAttribute('aria-pressed', String(on))
        b.append(el('span', '', about))
        return b
      }
      menu(host, pick, 'l',
        ...MODELS.map(m => item(m === model, m.name, m.about, () => void change(m, level))),
        el('hr'),
        item(level === 'low', 'think less', 'answers sooner', () => void change(model, 'low')),
        item(level === 'high', 'think more', 'better for files and code', () => void change(model, 'high')))
    })
    const show = () => {
      label.textContent = `${model.name} · ${level === 'high' ? 'thinks more' : 'thinks less'}`
    }
    pick.append(el('i', 'tri'))
    pick.setAttribute('aria-expanded', 'false')
    pick.setAttribute('aria-label', 'Model and thinking')
    pickers = [show]
    show()
    return pick
  }
  let pickers: (() => void)[] = []
  async function change(m: Model, l: Level) {
    if (chat) {
      if (state.busy) return say('Wait until the reply is finished, or stop it.')
      try {
        await bridge.setModel(m.id, l)
      } catch (e) {
        return say(explain(problemOf(e), m.name).text)
      }
    }
    ;[model, level, chosen] = [m, l, true]
    pickers.forEach(show => show())
  }

  /* ---- new session page ---- */
  function startPage(draft = '', problem = '') {
    chat = null
    state = empty()
    main.removeAttribute('aria-label')
    main.classList.remove('hot')
    speed.textContent = ''
    const list = el('div')
    list.setAttribute('role', 'radiogroup')
    list.setAttribute('aria-label', 'Folder')
    const typed = el('input', 'path')
    typed.placeholder = '~/path/to/folder, then Return'
    typed.setAttribute('aria-label', 'Folder path')
    typed.hidden = true
    const wide = el('p', 'warn', 'This is your whole home folder, or more. The model could read everything in it without asking. A smaller folder is safer.')
    const choose = (dir: string | null) => {
      folder = dir
      if (dir && !recent.includes(dir)) recent = [dir, ...recent].slice(0, 4)
      if (!chosen) [model, level] = dir ? [MUSE, 'high'] : [QWEN, 'low']
      pickers.forEach(show => show())
      drawList()
    }
    function drawList() {
      const option = (dir: string | null, name: string, about: string) => {
        const b = button('fr', name, () => choose(dir))
        b.setAttribute('role', 'radio')
        b.setAttribute('aria-checked', String(dir === folder))
        b.append(el('span', '', about))
        return b
      }
      list.replaceChildren(...recent.map(d => option(d, base(d), short(d))), option(null, 'just chat', 'no folder, so replies start sooner'))
      wide.hidden = !folder || !tooWide(folder, home)
    }
    typed.onkeydown = e => {
      if (e.isComposing) return
      if (e.key === 'Enter' && typed.value.trim()) {
        choose(tidyFolder(typed.value, home))
        typed.hidden = true
        text.focus()
      }
      if (e.key === 'Escape') typed.hidden = true
    }
    const more = el('div', 'more',
      button('fr', 'choose another folder', async () => {
        const dir = await bridge.pickFolder().catch(() => null)
        if (dir) choose(dir)
        text.focus()
      }),
      button('fr', 'type a path', () => {
        typed.hidden = !typed.hidden
        if (!typed.hidden) typed.focus()
      }))

    const text = el('textarea')
    text.placeholder = 'What do you want to do?'
    text.setAttribute('aria-label', 'First message')
    text.value = draft
    const go = button('go', 'start', () => void begin(text.value))
    const enable = () => (go.disabled = !text.value.trim())
    text.oninput = enable
    enable()
    text.onkeydown = e => {
      if (e.key !== 'Enter' || e.shiftKey || e.isComposing) return
      e.preventDefault()
      void begin(text.value)
    }
    const foot = el('div', 'foot')
    foot.append(modelPicker(foot), go)
    const error = el('p', 'warn', problem)
    error.setAttribute('role', 'alert')
    error.hidden = !problem
    drawList()
    main.replaceChildren(el('div', 'start', el('div', '', el('h3', '', 'Which folder should this work in?'), list, more, typed, wide, el('div', 'box', text, foot), error)))
    text.focus({ preventScroll: true })
  }

  async function begin(text: string) {
    if (!text.trim() || chat) return
    const dir = folder
    state = empty(dir)
    const mine = (chat = chatPage(text.trim().replace(/[.?!]+$/, '').split(/\s+/).slice(0, 12).join(' '), dir))
    dispatch({ type: 'sent', text })
    try {
      const real = await bridge.start({ dir, model: model.id, level })
      if (chat !== mine) return
      state = { ...state, dir: real && dir ? real : null }
      if (dir) {
        recent = [dir, ...recent.filter(d => d !== dir)].slice(0, 4)
        localStorage.setItem(RECENT, JSON.stringify(recent))
      }
    } catch (e) {
      if (chat !== mine) return
      if (dir) recent = recent.filter(d => d !== dir)
      return startPage(text, explain(problemOf(e), model.name).text)
    }
    await mine.deliver(text)
  }

  /* ---- chat page ---- */
  function chatPage(title: string, dir: string | null) {
    const drawn: { entry: Entry; element: HTMLElement }[] = []
    /** The first waiting request, and since when it has been the first one in view. */
    let current = { id: '', since: 0 }
    let stopping = false

    const log = el('div', 'log')
    log.tabIndex = -1
    const status = el('div', 'status')
    const jump = button('jump', '', () => (log.scrollTop = log.scrollHeight))
    const trouble = el('div', 'ask trouble')
    trouble.setAttribute('role', 'alert')
    trouble.hidden = true

    const box = el('textarea')
    box.rows = 1
    box.setAttribute('aria-label', 'Message')
    const mark = el('span', 'mark', '>')
    const stop = button('stop', '', () => void halt())
    stop.setAttribute('aria-label', 'Stop')
    stop.title = 'Stop'
    const form = el('form', '', mark, stop, box)
    const grow = () => {
      box.style.height = 'auto'
      box.style.height = Math.min(box.scrollHeight, 200) + 'px'
    }
    box.oninput = grow
    box.onkeydown = e => {
      if (e.key !== 'Enter' || e.shiftKey || e.isComposing) return
      e.preventDefault()
      const text = box.value
      if (!text.trim()) return
      if (state.busy) return say('Wait until the reply is finished, or stop it.')
      setBox('')
      dispatch({ type: 'sent', text })
      log.scrollTop = log.scrollHeight
      void deliver(text)
    }
    form.onsubmit = e => e.preventDefault()
    const setBox = (text: string) => {
      box.value = text
      grow()
    }

    const fresh = button('new', '', () => void newSession())
    fresh.append(el('span', 'plus', '+'), 'new session')
    fresh.setAttribute('aria-expanded', 'false')
    const header = el('header', '', el('b', '', title), el('span', '', dir ? short(dir) : 'just chat'), fresh)
    header.setAttribute('data-tauri-drag-region', '')

    const ring = el('span', 'ring')
    const used = el('span')
    const context = button('pick r', ring, showContext)
    context.append(used)
    context.setAttribute('aria-expanded', 'false')
    context.hidden = true
    context.setAttribute('aria-label', 'How full this chat is')
    const foot = el('div', 'foot')
    foot.append(modelPicker(foot), context)
    main.setAttribute('aria-label', title)
    main.replaceChildren(header, log, jump, trouble, form, foot)
    box.focus({ preventScroll: true })

    const k = (n: number) => (n < 1024 ? String(n) : Math.round(n / 1024) + 'k')
    function showContext() {
      const c = state.context
      if (!c) return
      const line = (a: string, b: string) => el('div', 'ln', a, el('span', 'c-dim', b))
      const fill = el('i')
      fill.style.width = Math.min(100, (c.used / c.limit) * 100) + '%'
      const shorten = button('it', 'shorten chat', async () => {
        closeMenus()
        if (state.busy) return say('Wait until the reply is finished, or stop it.')
        dispatch({ type: 'shortening' })
        await bridge.shorten().catch(e => dispatch({ type: 'ended', outcome: 'failed', error: explain(problemOf(e), model.name).text }))
      })
      shorten.append(el('span', '', 'summarize older messages to free space'))
      menu(foot, context, 'rt', line('chat is', Math.round((c.used / c.limit) * 100) + '% full'), el('div', 'meter', fill), line('used', k(c.used)), line('free', k(Math.max(0, c.limit - c.used))), shorten)
    }

    const does: Actions = {
      model: () => model.short,
      noUndo: () => state.noUndo,
      openLink: url => void bridge.openLink(url).catch(() => say('That link could not be opened.')),
      answer: async (id, answer) => {
        try {
          await bridge.answer(id, answer)
          if (document.activeElement === document.body) box.focus({ preventScroll: true })
          return null
        } catch (e) {
          return explain(problemOf(e), model.name).text
        }
      },
      askUndo: async () => {
        if (state.busy) return say('Wait until the reply is finished, or stop it.')
        try {
          dispatch({ type: 'undoList', changes: await bridge.undoList() })
        } catch (e) {
          dispatch({ type: 'problem', text: explain(problemOf(e), model.name).text })
        }
      },
      undo: async expected => {
        if (state.busy) return say('Wait until the reply is finished, or stop it.')
        // The page redraws a moment later, so a double click arrives here twice.
        if (state.entries.findLast(e => e.kind === 'undo')?.stage !== 'confirm') return
        dispatch({ type: 'undoing' })
        try {
          await bridge.undo(expected)
          dispatch({ type: 'undone' })
        } catch (e) {
          dispatch({ type: 'undoCancelled' })
          dispatch({ type: 'problem', text: explain(problemOf(e), model.name).text })
        }
      },
      keep: () => dispatch({ type: 'undoCancelled' }),
    }

    async function deliver(text: string, anyway = false) {
      trouble.hidden = true
      const back = () => {
        dispatch({ type: 'unsent' })
        setBox(box.value.trim() ? `${text}\n${box.value}` : text)
      }
      try {
        if (stopping || !(await bridge.send(text, anyway))) back()
      } catch (e) {
        if (chat?.box !== box) return
        back()
        const { text: words, offer } = explain(problemOf(e), model.name)
        const again = (anyway: boolean) => () => {
          const now = box.value
          if (!now.trim() || state.busy) return
          setBox('')
          dispatch({ type: 'sent', text: now })
          void deliver(now, anyway)
        }
        const other = model === MUSE ? QWEN : MUSE
        const change_ = button('', `use ${other.name}`, async () => {
          await change(other, level)
          again(false)()
        })
        const row = el('div', 'row', offer === 'anyway' && button('', 'load anyway', again(true)), offer !== 'other' && button('', 'try again', again(false)), offer !== 'retry' && change_)
        trouble.replaceChildren(el('b', '', words), row)
        trouble.hidden = false
      } finally {
        stopping = false
      }
    }
    async function halt() {
      stopping = state.busy?.what === 'loading'
      stop.disabled = true
      await bridge.stop().catch(e => say(explain(problemOf(e), model.name).text))
      stop.disabled = false
    }
    async function newSession() {
      const leave = async () => {
        closeMenus()
        chat = null
        await bridge.leave().catch(() => {})
        startPage()
      }
      if (!state.busy) return leave()
      menu(main, fresh, 'rt top', el('p', '', 'A reply is still running. A new session stops it.'), button('it', 'stop it and start new', () => void leave()), button('it', 'keep waiting', closeMenus))
    }

    const firstAsk = () => drawn.find(d => d.entry.kind === 'ask')
    /** Whether the answer buttons of a request can be seen right now. */
    const inView = (e: HTMLElement) => {
      const [row, area] = [e.querySelector('.answers')!.getBoundingClientRect(), log.getBoundingClientRect()]
      return row.top >= area.top && row.bottom <= area.bottom + 1
    }
    /** The first part of a request that was never completely on screen. */
    const hiddenPart = (e?: HTMLElement) => e?.querySelector<HTMLElement>('.exact:not([data-seen])')
    function key(e: KeyboardEvent) {
      const first = firstAsk()
      const active = document.activeElement
      const typing = active !== box && (active instanceof HTMLInputElement || active instanceof HTMLTextAreaElement)
      const answer = answerKey({
        key: e.key, repeat: e.repeat, modifier: e.metaKey || e.ctrlKey || e.altKey || e.isComposing, typing, boxEmpty: !box.value,
        waitingMs: first ? Date.now() - current.since : null,
        unseen: !!hiddenPart(first?.element),
      })
      if (!answer || !first || root.querySelector('.pop')) return
      e.preventDefault()
      if (!inView(first.element)) {
        // Never answer something that is not on screen.
        first.element.scrollIntoView({ block: 'end' })
        current.since = Date.now()
        return
      }
      if (answer === 'more') {
        const part = hiddenPart(first.element)!
        part.scrollBy({ top: part.clientHeight * 0.85 })
        current.since = Date.now()
        return
      }
      first.element.querySelector<HTMLButtonElement>(answer === 'allow' ? '.y' : '.n')?.click()
    }

    function show() {
      const atEnd = log.scrollHeight - log.scrollTop - log.clientHeight < 60
      status.remove()
      state.entries.forEach((entry, i) => {
        const old = drawn[i]
        if (old?.entry === entry) return
        const element = draw(entry, does)
        const was = old?.element.querySelector('details') ?? old?.element
        const is = element.querySelector('details') ?? element
        if (was instanceof HTMLDetailsElement && is instanceof HTMLDetailsElement) is.open = was.open
        if (old) old.element.replaceWith(element)
        else log.append(element)
        drawn[i] = { entry, element }
      })
      drawn.splice(state.entries.length).forEach(d => d.element.remove())
      log.append(status)

      const first = firstAsk()
      const id = first?.entry.kind === 'ask' ? first.entry.ask.id : ''
      if (id !== current.id) current = { id, since: Date.now() }
      drawn.forEach(d => d.element.classList.toggle('first', d === first))

      const busy = state.busy
      main.classList.toggle('hot', !!first)
      log.classList.toggle('working', !!busy)
      stop.hidden = !busy
      mark.hidden = !!busy
      box.placeholder = first ? 'press y or n, or use the buttons' : busy ? 'write the next message' : 'ask'
      const c = state.context
      context.hidden = !c
      if (c) {
        used.textContent = `${k(c.used)} / ${k(c.limit)}`
        ring.style.background = `conic-gradient(var(--ok) ${(c.used / c.limit) * 100}%, var(--line) 0)`
      }
      speed.textContent = state.speed ? `${state.speed.toFixed(1)} tok/s` : ''
      tick()
      if (atEnd) log.scrollTop = log.scrollHeight
      showJump()
    }
    function showJump() {
      const first = firstAsk()
      const hidden = first && !inView(first.element)
      const far = log.scrollHeight - log.scrollTop - log.clientHeight > 200
      jump.hidden = !hidden && !(far && state.busy)
      jump.textContent = hidden ? 'needs your answer ↓' : 'newest ↓'
    }
    log.onscroll = showJump
    function tick() {
      const busy = state.busy
      const words = { loading: `loading ${model.name}`, reading: 'reading', thinking: 'thinking', writing: 'writing', working: 'working', shortening: 'shortening', background: 'a command is still running', waiting: '' }
      const text = busy ? words[busy.what] : ''
      const line = busy && text ? `${text} · ${clock(Math.max(0, Math.round((Date.now() - busy.since) / 1000)))}` : ''
      // Open thinking already has a line of its own, which can be unfolded.
      const last = drawn.at(-1)
      const open = last?.entry.kind === 'thinking' && last.entry.seconds === null ? last.element.querySelector('summary') : null
      if (open && line) open.textContent = line
      status.textContent = line
      status.hidden = !line || !!open
    }
    return { box, deliver, show, tick, key, newSession }
  }

  /* ---- keeping it current ---- */
  let planned = false
  function dispatch(event: PageEvent) {
    if (!chat) return
    state = reduce(state, event, Date.now())
    if (planned) return
    planned = true
    // A hidden window gets no animation frames, but the page must stay current.
    const run = () => {
      if (!planned) return
      planned = false
      chat?.show()
    }
    requestAnimationFrame(run)
    setTimeout(run, 100)
  }
  bridge.onEvent(dispatch)
  addEventListener('pointerdown', e => {
    if (!(e.target as Element).closest('.pop, [aria-expanded]')) closeMenus()
  })
  addEventListener('keydown', e => {
    if (e.key === 'Escape') closeMenus()
    if (e.metaKey && e.key === 'n' && chat) {
      e.preventDefault()
      void chat.newSession()
    } else chat?.key(e)
  }, true)
  setInterval(() => {
    chat?.tick()
    showTime()
  }, 1000)
  setInterval(() => void showMemory(), 5000)
  showTime()
  void showMemory()
  startPage()
}
