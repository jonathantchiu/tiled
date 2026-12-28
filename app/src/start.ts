import type { Bridge } from './bridge.ts'
import { button, el } from './dom.ts'
import { modelPicker, type Choice } from './menus.ts'
import { MUSE, QWEN } from './models.ts'
import { folders } from './sessions.ts'
import { tidyFolder, tooWide } from './text.ts'
import type { Session } from './types.ts'

const RECENT = 'recent-folders'
const MOST = 4

export interface StartPage {
  element: HTMLElement
  shown(): void
  choose(dir: string | null): void
  /** Puts back a message that could not be sent, and says why. */
  failed(text: string, why: string): void
  /** Remembers a folder that was really used. */
  used(dir: string): void
  sessions(list: Session[]): void
}

/** The page for a new session. There is one, so what was typed stays. */
export function startPage(bridge: Bridge, home: string, short: (dir: string) => string, begin: (text: string, dir: string | null, choice: Choice) => void): StartPage {
  const base = (dir: string) => dir.split('/').pop() || dir
  let recent: string[] = []
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(RECENT) ?? '[]')
    if (Array.isArray(saved)) recent = saved.filter(d => typeof d === 'string').slice(0, MOST)
  } catch { /* An unreadable list only means no recent folders. */ }
  let folder: string | null = recent[0] ?? null
  const fitting = (): Choice => (folder ? { model: MUSE, level: 'high' } : { model: QWEN, level: 'low' })
  let choice = fitting()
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
  const wide = el('p', 'warn', 'This is your whole home folder, or more. The model could read everything in it without asking. A smaller folder is safer.')

  function choose(dir: string | null) {
    folder = dir
    if (dir && !recent.includes(dir)) recent = [dir, ...recent].slice(0, MOST)
    if (!chosen) choice = fitting()
    picker.show()
    draw()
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
      if (text.isConnected) text.focus()
    }),
    button('fr', 'type a path', () => {
      typed.hidden = !typed.hidden
      if (!typed.hidden) typed.focus()
    }))

  const text = el('textarea')
  text.placeholder = 'What do you want to do?'
  text.setAttribute('aria-label', 'First message')
  const go = button('go', 'start', send)
  const error = el('p', 'warn')
  error.setAttribute('role', 'alert')
  error.hidden = true
  function put(value: string, problem = '') {
    text.value = value
    go.disabled = !value.trim()
    error.textContent = problem
    error.hidden = !problem
  }
  function send() {
    const first = text.value
    if (!first.trim()) return
    put('')
    begin(first, folder, choice)
  }
  text.oninput = () => (go.disabled = !text.value.trim())
  text.onkeydown = e => {
    if (e.key !== 'Enter' || e.shiftKey || e.isComposing) return
    e.preventDefault()
    send()
  }
  const foot = el('div', 'foot')
  const picker = modelPicker(foot, () => choice, c => {
    ;[choice, chosen] = [c, true]
    picker.show()
  })
  foot.append(picker.element, go)
  put('')
  draw()
  const element = el('main', 'tile chat', el('div', 'start', el('div', '', el('h3', '', 'Which folder should this work in?'), list, more, typed, wide, el('div', 'box', text, foot), error)))
  element.setAttribute('aria-label', 'New session')

  return {
    element,
    shown: () => text.focus({ preventScroll: true }),
    choose,
    failed: (first, why) => put(text.value.trim() ? `${first}\n${text.value}` : first, why),
    used(dir) {
      recent = [dir, ...recent.filter(d => d !== dir)].slice(0, MOST)
      folder = dir
      localStorage.setItem(RECENT, JSON.stringify(recent))
      draw()
    },
    sessions(all) {
      count.clear()
      for (const f of folders(all)) {
        if (!f.dir) continue
        count.set(f.dir, f.sessions.length)
        if (!recent.includes(f.dir) && recent.length < MOST) recent.push(f.dir)
      }
      draw()
    },
  }
}
