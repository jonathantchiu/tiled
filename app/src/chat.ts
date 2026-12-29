import type { Bridge } from './bridge.ts'
import { button, el, paneHeader } from './dom.ts'
import { draw, type Actions } from './entries.ts'
import { accessPicker, closeMenus, menu, modelPicker, type Choice } from './menus.ts'
import { modelOf, MUSE, QWEN } from './models.ts'
import { recall } from './recall.ts'
import { skillPicker } from './slash.ts'
import { answerKey, empty, explain, problemOf, reduce, reopened, type ChatState, type Entry, type PageEvent } from './state.ts'
import { clock, WIDE } from './text.ts'
import type { Mode, Opened } from './types.ts'

/** What a chat needs from the page around it. */
export interface Frame {
  bridge: Bridge
  say(text: string): void
  short(dir: string): string
  home: string
  /** True for the home folder and anything above it. */
  wide(dir: string): boolean
  /** The title of another chat. */
  title(session: string): string | undefined
  /** Something changed that also shows outside the chat. */
  changed(): void
  /** A message went out. */
  sent(session: string): void
  /** The chat got a new folder. */
  moved(session: string, dir: string): void
  close(pane: HTMLElement): void
}
export interface About extends Choice {
  title: string
  dir: string | null
}
export interface Pane {
  element: HTMLElement
  /** null until the engine has made the session. */
  session(): string | null
  state(): ChatState
  dispatch(event: PageEvent): void
  /** Call when the pane is on the page, and before it leaves. */
  shown(): void
  hidden(): void
  /** Whether this is the pane that gets the keys. */
  activate(on: boolean): void
  focus(): void
  rename(title: string): void
  key(e: KeyboardEvent): void
  tick(): void
  /** What is typed but not sent. */
  draft(): string
  /** The session of a new chat exists now. */
  begin(session: string, dir: string | null): void
  deliver(text: string, skill: string | null): Promise<void>
  /** Shows a saved chat, as soon as `open` has it. */
  load(session: string): Promise<void>
}

const WAIT = 'Wait until the reply is finished, or stop it.'

export function chatPane(about: About, frame: Frame): Pane {
  const { bridge, say } = frame
  let { model, level, title, dir } = about
  let session: string | null = null
  let state = empty(dir)
  let opening = false
  let changing = false
  let blocked: Opened['blocked'] = null
  let visible = false
  let active = false
  /** The model was already asked for since the last message. */
  let prepared = false
  /** Where the log was scrolled to when the pane was left. null is the end. */
  let place: number | null = null
  /** The person stopped a new chat before its session existed. */
  let stopping = false
  const drawn: { entry: Entry; element: HTMLElement }[] = []
  /** The first waiting request, and since when it has been the first one in view. */
  let current = { id: '', since: 0 }

  const words = (e: unknown) => explain(problemOf(e), model.name, frame.title)

  const log = el('div', 'log')
  log.tabIndex = -1
  const status = el('div', 'status')
  const jump = button('jump', '', () => (log.scrollTop = log.scrollHeight))
  const trouble = el('div', 'ask trouble')
  trouble.setAttribute('role', 'alert')
  trouble.hidden = true

  /* ---- message box ---- */
  const box = el('textarea')
  box.rows = 1
  box.setAttribute('aria-label', 'Message')
  const mark = el('span', 'mark', '>')
  const stop = button('stop', '', () => void halt())
  stop.setAttribute('aria-label', 'Stop')
  stop.title = 'Stop'
  const form = el('form', '', mark, stop, box)
  const skills = skillPicker(form, box, bridge, say)
  box.before(skills.chip)
  const grow = () => {
    if (!visible) return
    box.style.height = 'auto'
    box.style.height = Math.min(box.scrollHeight, 200) + 'px'
  }
  const setBox = (text: string) => {
    box.value = text
    grow()
  }
  const earlier = recall(() => state.entries.flatMap(e => (e.kind === 'you' ? [{ text: e.text, skill: e.skill ?? null }] : [])))
  /** Up and down show earlier messages, unless the caret can still move within the text. */
  function recalled(e: KeyboardEvent): boolean {
    const by = e.key === 'ArrowUp' ? -1 : e.key === 'ArrowDown' ? 1 : null
    if (!by || e.shiftKey || e.altKey || e.ctrlKey || e.metaKey || e.isComposing || box.selectionStart !== box.selectionEnd) return false
    const now = { text: box.value, skill: skills.skill() }
    const caret = box.selectionStart
    const oneLine = box.scrollHeight < 2 * parseFloat(getComputedStyle(box).lineHeight)
    if (!(oneLine || (by === -1 && caret === 0) || (caret === now.text.length && earlier.showing(now)))) return false
    const next = earlier.step(now, by)
    if (!next) return false
    e.preventDefault()
    skills.set(next.skill)
    setBox(next.text)
    box.setSelectionRange(next.text.length, next.text.length)
    box.scrollTop = box.scrollHeight
    prepare()
    return true
  }
  box.oninput = () => {
    grow()
    skills.typed()
    prepare()
  }
  function prepare() {
    if (prepared || state.busy || !session || !box.value) return
    prepared = true
    void bridge.prepare(model.id).catch(() => {})
  }
  box.onkeydown = e => {
    if (skills.key(e) || recalled(e)) return
    if (e.key !== 'Enter' || e.shiftKey || e.isComposing) return
    e.preventDefault()
    send(false)
  }
  form.onsubmit = e => e.preventDefault()
  function send(anyway: boolean) {
    const [text, skill] = [box.value, skills.skill()]
    if (!text.trim() && !skill) return
    if (opening) return say('This chat is still opening.')
    if (blocked) return say('Choose the folder of this chat first.')
    if (!session) return say('This chat could not be opened.')
    if (state.busy) return say(WAIT)
    if (changing) return say('The model is still being changed. Try again in a moment.')
    setBox('')
    skills.set(null)
    earlier.reset()
    prepared = false
    dispatch({ type: 'sent', text, ...(skill && { skill }) })
    log.scrollTop = log.scrollHeight
    void deliver(text, skill, anyway)
  }

  /* ---- header and footer ---- */
  const name = el('b')
  const where = el('span')
  const header = paneHeader(() => frame.close(element), name, where)

  const ring = el('span', 'ring')
  const used = el('span')
  const context = button('pick r', ring, showContext)
  context.append(used)
  context.setAttribute('aria-expanded', 'false')
  context.hidden = true
  context.setAttribute('aria-label', 'How full this chat is')
  const foot = el('div', 'foot')
  const picker = modelPicker(foot, () => ({ model, level }), c => void change(c))
  const access = accessPicker(foot, () => (dir ? state.mode : null), {
    set: mode => void allow(mode),
    whole: () => void giveFolder(frame.home),
    folder: () => void pickFolder(),
    edits: () => !!dir && !frame.wide(dir),
  })
  foot.append(picker.element, access.element, context)
  const element = el('main', 'tile chat', header, log, jump, trouble, form, foot)

  function label() {
    name.textContent = title
    where.textContent = dir ? frame.short(dir) : 'just chat'
    element.setAttribute('aria-label', title)
    picker.show()
    access.show()
  }
  label()

  async function allow(mode: Mode) {
    if (!session || opening) return say('This chat is not open yet.')
    try {
      await bridge.setMode(session, mode)
    } catch (e) {
      return say(words(e).text)
    }
    // What already waits is covered too. For safe actions, the app itself answers what is safe.
    for (const e of state.entries) {
      if (e.kind !== 'ask' || !(mode === 'bypass' || (mode === 'edits' && e.ask.canAllowEdits))) continue
      const problem = await does.answer(e.ask.id, { kind: 'allow' })
      if (problem) return say(problem)
    }
  }

  /** True when the chat now uses this model. */
  async function change(to: Choice): Promise<boolean> {
    if (state.busy) return say(WAIT), false
    if (!session || opening) return say('This chat is not open yet.'), false
    if (changing) return false
    changing = true
    try {
      await bridge.setModel(session, to.model.id, to.level)
    } catch (e) {
      return say(words(e).text), false
    } finally {
      changing = false
    }
    ;({ model, level } = to)
    prepared = false
    picker.show()
    return true
  }

  const k = (n: number) => (n < 1024 ? String(n) : Math.round(n / 1024) + 'k')
  function showContext() {
    const c = state.context
    if (!c) return
    const line = (a: string, b: string) => el('div', 'ln', a, el('span', 'c-dim', b))
    const fill = el('i')
    fill.style.width = Math.min(100, (c.used / c.limit) * 100) + '%'
    const shorten = button('it', 'shorten chat', async () => {
      closeMenus()
      if (state.busy) return say(WAIT)
      if (!session || blocked || changing) return
      dispatch({ type: 'shortening' })
      try {
        if (!(await bridge.shorten(session))) dispatch({ type: 'ended', outcome: 'stopped', error: null })
      } catch (e) {
        dispatch({ type: 'ended', outcome: 'failed', error: words(e).text })
      }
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
        await bridge.answer(session!, id, answer)
        if (active && document.activeElement === document.body) box.focus({ preventScroll: true })
        return null
      } catch (e) {
        return words(e).text
      }
    },
    askUndo: async () => {
      if (state.busy) return say(WAIT)
      try {
        dispatch({ type: 'undoList', changes: await bridge.undoList(session!) })
      } catch (e) {
        dispatch({ type: 'problem', text: words(e).text })
      }
    },
    undo: async expected => {
      if (state.busy) return say(WAIT)
      // The page redraws a moment later, so a double click arrives here twice.
      if (state.entries.findLast(e => e.kind === 'undo')?.stage !== 'confirm') return
      dispatch({ type: 'undoing' })
      try {
        await bridge.undo(session!, expected)
        dispatch({ type: 'undone' })
      } catch (e) {
        dispatch({ type: 'undoCancelled' })
        dispatch({ type: 'problem', text: words(e).text })
      }
    },
    keep: () => dispatch({ type: 'undoCancelled' }),
  }

  /* ---- sending ---- */
  function showTrouble(text: string, ...buttons: (HTMLElement | false)[]) {
    trouble.replaceChildren(el('b', '', text), el('div', 'row', ...buttons))
    trouble.hidden = false
  }
  async function pickFolder() {
    const picked = await bridge.pickFolder().catch(() => null)
    if (!picked) return
    if (!frame.wide(picked)) return giveFolder(picked)
    showTrouble(WIDE, button('', 'use it anyway', () => void giveFolder(picked)), button('', 'choose another folder', () => void pickFolder()))
  }
  async function giveFolder(picked: string) {
    if (state.busy) return say(WAIT)
    if (!session || opening) return say('This chat is not open yet.')
    const had = dir
    try {
      dir = await bridge.relocate(session, picked)
    } catch (e) {
      return say(words(e).text)
    }
    blocked = null
    trouble.hidden = true
    dispatch({ type: 'relocated', dir })
    label()
    frame.moved(session, dir)
    // The person most likely wants what the chat could not do before.
    const last = state.entries.findLast(e => e.kind === 'you')
    if (!had && !box.value && last?.kind === 'you') setBox(last.text)
    if (active) box.focus({ preventScroll: true })
  }
  function askFolder() {
    const what = blocked === 'moved' ? 'The engine moved this chat to another folder.' : `The folder ${dir ? frame.short(dir) : ''} was moved or deleted.`
    showTrouble(`${what} You can still read this chat.`, button('', 'choose its new folder', () => void pickFolder()))
  }

  async function deliver(text: string, skill: string | null, anyway = false) {
    trouble.hidden = true
    const back = () => {
      dispatch({ type: 'unsent' })
      setBox(box.value.trim() ? `${text}\n${box.value}` : text)
      if (!skills.skill()) skills.set(skill)
    }
    try {
      if (stopping || !(await bridge.send(session!, text, skill, anyway))) back()
      else frame.sent(session!)
    } catch (e) {
      back()
      const problem = problemOf(e)
      if (problem.kind === 'noFolder') {
        blocked = 'missing'
        return askFolder()
      }
      const { text: why, offer } = words(problem)
      const use = (other: Choice['model']) => button('', `use ${other.short}${offer === 'share' ? ' here' : ''}`, async () => {
        if (await change({ model: other, level })) send(false)
      })
      showTrouble(why,
        offer === 'anyway' && button('', 'load anyway', () => send(true)),
        problem.kind === 'otherModel' && use(modelOf(problem.info.model)),
        offer !== 'other' && button('', 'try again', () => send(false)),
        offer !== 'retry' && offer !== 'share' && use(model === MUSE ? QWEN : MUSE))
    } finally {
      stopping = false
    }
  }
  async function halt() {
    if (!session) return void (stopping = true)
    stop.disabled = true
    await bridge.stop(session).catch(e => say(words(e).text))
    stop.disabled = false
  }

  /* ---- keys ---- */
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
    if (!answer || !first || document.querySelector('.pop')) return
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

  /* ---- drawing ---- */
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
    element.classList.toggle('hot', !!first)
    log.classList.toggle('working', !!busy)
    stop.hidden = !busy
    mark.hidden = !!busy
    access.show()
    hint()
    const c = state.context
    context.hidden = !c
    if (c) {
      used.textContent = `${k(c.used)} / ${k(c.limit)}`
      ring.style.background = `conic-gradient(var(--ok) ${(c.used / c.limit) * 100}%, var(--line) 0)`
    }
    tick()
    if (atEnd) log.scrollTop = log.scrollHeight
    showJump()
  }
  function hint() {
    box.placeholder = firstAsk() ? (active ? 'press y or n, or use the buttons' : 'needs your answer') : state.busy ? 'write the next message' : 'ask, or / for skills'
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
    const names = { loading: `loading ${model.name}`, reading: 'reading', thinking: 'thinking', writing: 'writing', working: 'working', shortening: 'shortening', background: 'a command is still running', waiting: '' }
    const text = busy ? names[busy.what] : ''
    const line = opening ? 'opening' : busy && text ? `${text} · ${clock(Math.max(0, Math.round((Date.now() - busy.since) / 1000)))}` : ''
    // Open thinking already has a line of its own, which can be unfolded.
    const last = drawn.at(-1)
    const open = last?.entry.kind === 'thinking' && last.entry.seconds === null ? last.element.querySelector('summary') : null
    if (open && line) open.textContent = line
    status.textContent = line
    status.hidden = !line || !!open
  }
  let planned = false
  function dispatch(event: PageEvent) {
    state = reduce(state, event, Date.now())
    frame.changed()
    if (planned || !visible) return
    planned = true
    // A hidden window gets no animation frames, but the page must stay current.
    const run = () => {
      if (!planned) return
      planned = false
      if (visible) show()
    }
    requestAnimationFrame(run)
    setTimeout(run, 100)
  }

  async function load(id: string) {
    opening = true
    trouble.hidden = true
    if (visible) show()
    try {
      const o = await bridge.open(id)
      session = id
      ;[state, dir, title, model, level, blocked] = [reopened(o), o.dir, o.title, modelOf(o.model), o.level, o.blocked]
      place = null
      label()
      if (blocked) askFolder()
    } catch (e) {
      showTrouble(words(e).text, button('', 'try again', () => void load(id)))
    }
    opening = false
    frame.changed()
    if (visible) {
      show()
      if (session) log.scrollTop = log.scrollHeight
    }
  }

  return {
    element, dispatch, key, tick, deliver, load,
    session: () => session,
    state: () => state,
    draft: () => box.value,
    begin(id, real) {
      ;[session, dir] = [id, real]
      state = { ...state, dir }
      label()
    },
    shown() {
      visible = true
      show()
      log.scrollTop = place ?? log.scrollHeight
      showJump()
      grow()
    },
    activate(on) {
      // A key that was meant for the chat before must not answer a request here.
      if (on && !active) current.since = Date.now()
      active = on
      element.classList.toggle('on', on)
      hint()
    },
    focus: () => box.focus({ preventScroll: true }),
    rename(next) {
      title = next
      label()
    },
    hidden() {
      place = log.scrollHeight - log.scrollTop - log.clientHeight < 60 ? null : log.scrollTop
      visible = false
    },
  }
}
