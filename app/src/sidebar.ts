import { button, el } from './dom.ts'
import { folders, strongest, type Dot } from './sessions.ts'
import type { Session } from './types.ts'

const FOLDED = 'folded-folders'

export interface List {
  sessions: Session[]
  /** The session that gets the keys. */
  current: string | null
  /** Every session on screen. */
  shown: string[]
  dot(id: string): Dot
  /** What stands in for the list while it is loading or when that failed. */
  note: string
  failed: boolean
}
export interface Does {
  /** `how` is 'click' when a second click may follow. */
  open(id: string, how: 'click' | 'here' | 'beside'): void
  /** Opens the menu of a session. */
  more(id: string, from: HTMLElement): void
  settings(): void
  /** Without a folder, the start page keeps the one it had. */
  fresh(dir?: string | null): void
  retry(): void
  short(dir: string): string
  home: string
}

export function saved<T>(key: string, read: (value: unknown) => T): T {
  try {
    return read(JSON.parse(localStorage.getItem(key) ?? 'null'))
  } catch {
    return read(null) // Unreadable is the same as never saved.
  }
}

export interface Sidebar {
  element: HTMLElement
  draw(list: List): void
  /** The row of a session, or of its folder when that is folded. */
  row(id: string): HTMLElement | null
}

export function sidebar(does: Does): Sidebar {
  const folded = saved(FOLDED, v => new Set(Array.isArray(v) ? v.filter(d => typeof d === 'string') : []))
  let look: List | null = null
  let drawn = ''

  const fresh = button('new', '', () => does.fresh())
  fresh.append(el('span', 'plus', '+'), 'new session')
  fresh.title = '⌘N'
  const list = el('div', 'sessions')
  const settings = button('new settle', 'settings', does.settings)
  settings.title = '⌘,'
  settings.dataset.menu = ''
  const element = el('nav', 'tile nav', fresh, list, settings)
  element.setAttribute('aria-label', 'Sessions')

  /* ---- list ---- */
  const mark = (dot: Dot) => {
    if (!dot) return null
    const e = el('span', 'st ' + dot)
    e.title = dot === 'ask' ? 'Waiting for your answer' : 'Working'
    e.setAttribute('role', 'img')
    e.setAttribute('aria-label', e.title)
    return e
  }
  function draw(next: List) {
    look = next
    const groups = folders(next.sessions, does.home).map(f => ({ ...f, off: folded.has(f.dir ?? ''), dots: f.sessions.map(s => next.dot(s.id)) }))
    // Text arrives many times a second, but the list seldom changes.
    const now = JSON.stringify([groups, next.current, next.shown, next.note, next.failed])
    if (now === drawn) return
    drawn = now
    const [top, focus] = [list.scrollTop, (document.activeElement as HTMLElement | null)?.dataset.key]

    const rows = groups.flatMap(({ dir, name, sessions, off, dots }) => {
      const title = button('nm', '', () => {
        if (!folded.delete(dir ?? '')) folded.add(dir ?? '')
        localStorage.setItem(FOLDED, JSON.stringify([...folded]))
        draw(look!)
      })
      title.append(el('i', 'tri'), el('span', '', name))
      title.title = dir ? does.short(dir) : 'Chats without a folder'
      title.setAttribute('aria-expanded', String(!off))
      title.dataset.key = 'folder ' + dir
      const add = button('add', '+', () => does.fresh(dir))
      add.setAttribute('aria-label', dir ? `New session in ${name}` : 'New chat without a folder')
      add.dataset.key = 'add ' + dir
      const head = el('div', 'fold' + (off ? ' shut' : ''), title, off && mark(strongest(dots)), add)
      head.dataset.row = 'folder ' + dir
      if (off) return [head]
      return [head, ...sessions.map((s, i) => {
        const open = button('nm', s.title, () => {})
        // A click from the keyboard has no count.
        open.onclick = e => does.open(s.id, e.shiftKey ? 'beside' : e.detail ? 'click' : 'here')
        open.onkeydown = e => {
          if (e.key !== 'Enter' || !e.shiftKey) return
          e.preventDefault()
          does.open(s.id, 'beside')
        }
        open.title = `${s.title}\nDouble-click to add on the right`
        open.dataset.key = s.id
        const on = s.id === next.current
        if (on) open.setAttribute('aria-current', 'page')
        const more = button('add', '…', () => does.more(s.id, more))
        more.setAttribute('aria-label', `More for ${s.title}`)
        more.dataset.key = 'more ' + s.id
        more.dataset.menu = ''
        const row = el('div', 'row' + (on ? ' on' : next.shown.includes(s.id) ? ' seen' : ''), open, mark(dots[i]!), more)
        row.dataset.row = s.id
        row.oncontextmenu = e => {
          e.preventDefault()
          does.more(s.id, more)
        }
        return row
      })]
    })
    const note = next.note && el('p', 'c-dim', next.note)
    list.replaceChildren(...[note, next.failed && button('it', 'try again', does.retry), ...rows].filter(e => e instanceof HTMLElement))
    list.scrollTop = top
    if (focus) [...list.querySelectorAll<HTMLElement>('[data-key]')].find(e => e.dataset.key === focus)?.focus({ preventScroll: true })
  }
  return {
    element, draw,
    row(id) {
      const find = (key: string) => [...list.querySelectorAll<HTMLElement>('[data-row]')].find(e => e.dataset.row === key) ?? null
      const session = look?.sessions.find(s => s.id === id)
      return find(id) ?? (session ? find('folder ' + session.dir) : null)
    },
  }
}
