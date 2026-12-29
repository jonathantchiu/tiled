import type { Bridge } from './bridge.ts'
import { button, el, paneHeader } from './dom.ts'
import { accessPicker, modelPicker, type Choice } from './menus.ts'
import { MUSE, QWEN } from './models.ts'
import { folders } from './sessions.ts'
import { skillPicker } from './slash.ts'
import { tidyFolder, tooWide, WIDE } from './text.ts'
import type { Mode, Session } from './types.ts'

const RECENT = 'recent-folders'
const MOST = 4

export interface StartPage {
  element: HTMLElement
  focus(): void
  /** Nothing is typed yet. */
  isEmpty(): boolean
  choose(dir: string | null): void
  /** Puts back a message that could not be sent, and says why. */
  failed(text: string, skill: string | null, why: string): void
  /** Remembers a folder that was really used. */
  used(dir: string): void
  sessions(list: Session[]): void
}

/** The page for a new session. There is one, so what was typed stays. */
export function startPage(bridge: Bridge, home: string, short: (dir: string) => string, does: {
  begin(text: string, skill: string | null, dir: string | null, choice: Choice, mode: Mode): void
  close(page: HTMLElement): void
  say(text: string): void
}): StartPage {
  const base = (dir: string) => dir.split('/').pop() || dir
  let recent: string[] = []
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(RECENT) ?? '[]')
    if (Array.isArray(saved)) recent = saved.filter(d => typeof d === 'string' && d !== home).slice(0, MOST)
  } catch { /* An unreadable list only means no recent folders. */ }
  let folder: string | null = recent[0] ?? home
  const fitting = (): Choice => (folder ? { model: MUSE, level: 'high' } : { model: QWEN, level: 'low' })
  let choice = fitting()
  /** For the next session only. */
  let mode: Mode = 'ask'
  /** The person chose a model, so picking a folder no longer changes it. */
  let chosen = false
  const count = new Map<string, number>()

  const list = el('div')
  list.setAttribute('role', 'radiogroup')
  list.setAttribute('aria-label', 'Folder')
  const typed = el('input', 'path')
  typed.placeholder = '~/path/to/folder, then Return'
  typed.setAttribute('aria-label', 'Folder path')
  typed.hidden = true
  const wide = el('p', 'warn', WIDE)

  function choose(dir: string | null) {
    folder = dir
    if (dir && dir !== home && !recent.includes(dir)) recent = [dir, ...recent].slice(0, MOST)
    if (!chosen) choice = fitting()
    if (mode === 'edits') allow('ask')
    picker.show()
    draw()
  }
  function allow(next: Mode) {
    mode = next
    access.show()
  }
  function draw() {
    const option = (dir: string | null, name: string, about: string) => {
      const b = button('fr', name, () => choose(dir))
      b.setAttribute('role', 'radio')
      b.setAttribute('aria-checked', String(dir === folder))
      const n = dir ? (count.get(dir) ?? 0) : 0
      b.append(el('span', '', about))
      if (n) b.append(el('em', '', `${n} session${n === 1 ? '' : 's'}`))
      return b
    }
    list.replaceChildren(...recent.map(d => option(d, base(d), short(d))), option(home, 'whole Mac', 'finds files anywhere, asks before it acts'), option(null, 'just chat', 'only talks: no files, no commands'))
    access.element.hidden = !folder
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
      if (text.isConnected) text.focus()
    }),
    button('fr', 'type a path', () => {
      typed.hidden = !typed.hidden
      if (!typed.hidden) typed.focus()
    }))

  const text = el('textarea')
  text.placeholder = 'What do you want to do? Type / for skills.'
  text.setAttribute('aria-label', 'First message')
  const go = button('go', 'start', send)
  const error = el('p', 'warn')
  const foot = el('div', 'foot')
  const box = el('div', 'box', text, foot)
  const skills = skillPicker(box, text, bridge, does.say)
  text.before(skills.chip)
  error.setAttribute('role', 'alert')
  error.hidden = true
  const ready = () => (go.disabled = !text.value.trim() && !skills.skill())
  function put(value: string, problem = '') {
    text.value = value
    ready()
    error.textContent = problem
    error.hidden = !problem
  }
  function send() {
    const [first, skill] = [text.value, skills.skill()]
    if (!first.trim() && !skill) return
    skills.set(null)
    put('')
    prepared = false
    does.begin(first, skill, folder, choice, mode)
    allow('ask')
  }
  let prepared = false
  text.oninput = () => {
    ready()
    skills.typed()
    if (prepared || !text.value) return
    prepared = true
    void bridge.prepare(choice.model.id).catch(() => {})
  }
  text.onkeydown = e => {
    if (skills.key(e)) return ready()
    if (e.key !== 'Enter' || e.shiftKey || e.isComposing) return
    e.preventDefault()
    send()
  }
  const picker = modelPicker(foot, () => choice, c => {
    ;[choice, chosen, prepared] = [c, true, false]
    picker.show()
  })
  const access = accessPicker(foot, () => mode, { set: allow, whole() {}, folder() {}, edits: () => !!folder && !tooWide(folder, home) })
  foot.append(picker.element, access.element, go)
  put('')
  draw()
  const element = el('main', 'tile chat starting', paneHeader(() => does.close(element), el('b', '', 'new session')), el('div', 'start', el('div', '', el('h3', '', 'Which folder should this work in?'), list, more, typed, wide, box, error)))
  element.setAttribute('aria-label', 'New session')

  return {
    element,
    focus: () => text.focus({ preventScroll: true }),
    isEmpty: () => !text.value.trim() && !skills.skill(),
    choose,
    failed(first, skill, why) {
      if (!skills.skill()) skills.set(skill)
      put(text.value.trim() ? `${first}\n${text.value}` : first, why)
    },
    used(dir) {
      if (dir === home) return
      recent = [dir, ...recent.filter(d => d !== dir)].slice(0, MOST)
      // Not the choice on the page: the person may already be choosing for the next session.
      localStorage.setItem(RECENT, JSON.stringify(recent))
      draw()
    },
    sessions(all) {
      count.clear()
      for (const f of folders(all)) {
        if (!f.dir) continue
        count.set(f.dir, f.sessions.length)
        if (f.dir !== home && !recent.includes(f.dir) && recent.length < MOST) recent.push(f.dir)
      }
      draw()
    },
  }
}
