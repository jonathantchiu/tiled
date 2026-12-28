import { button, el } from './dom.ts'
import { folders, strongest, type Dot } from './sessions.ts'
import type { Session } from './types.ts'

const WIDTH = { key: 'sidebar-width', usual: 270, least: 190, most: 460, chat: 380 }
const FOLDED = 'folded-folders'

export interface Look {
  sessions: Session[]
  /** The session on screen. */
  current: string | null
  dot(id: string): Dot
  /** What stands in for the list while it is loading or when that failed. */
  note: string
  failed: boolean
}
export interface Does {
  open(id: string): void
  /** Without a folder, the start page keeps the one it had. */
  fresh(dir?: string | null): void
  retry(): void
  short(dir: string): string
}

function saved<T>(key: string, read: (value: unknown) => T): T {
  try {
    return read(JSON.parse(localStorage.getItem(key) ?? 'null'))
  } catch {
    return read(null) // Unreadable is the same as never saved.
  }
}

export function sidebar(does: Does): { element: HTMLElement; edge: HTMLElement; draw(look: Look): void } {
  const folded = saved(FOLDED, v => new Set(Array.isArray(v) ? v.filter(d => typeof d === 'string') : []))
  let width = saved(WIDTH.key, v => (typeof v === 'number' ? v : WIDTH.usual))
  let look: Look | null = null
  let drawn = ''

  const fresh = button('new', '', () => does.fresh())
  fresh.append(el('span', 'plus', '+'), 'new session')
  fresh.title = '⌘N'
  const list = el('div', 'sessions')
  const element = el('nav', 'tile nav', fresh, list)
  element.setAttribute('aria-label', 'Sessions')

  /* ---- width ---- */
  const edge = el('div', 'gut')
  edge.tabIndex = 0
  for (const [name, value] of Object.entries({ role: 'separator', 'aria-label': 'Sidebar width', 'aria-orientation': 'vertical', 'aria-valuemin': WIDTH.least, 'aria-valuemax': WIDTH.most })) edge.setAttribute(name, String(value))
  /** The chosen width is kept, but a small window shows less of it. */
  function size(to: number, keep = true) {
    const w = Math.round(Math.max(WIDTH.least, Math.min(WIDTH.most, to)))
    if (keep) {
      width = w
      localStorage.setItem(WIDTH.key, String(w))
    }
    element.style.width = Math.max(WIDTH.least, Math.min(w, innerWidth - WIDTH.chat)) + 'px'
    edge.setAttribute('aria-valuenow', String(w))
  }
  edge.onpointerdown = e => {
    e.preventDefault()
    edge.setPointerCapture(e.pointerId)
    const off = element.offsetWidth - e.clientX
    edge.onpointermove = m => size(m.clientX + off)
  }
  edge.onpointerup = edge.onpointercancel = () => (edge.onpointermove = null)
  edge.ondblclick = () => size(WIDTH.usual)
  edge.onkeydown = e => {
    const by = { ArrowLeft: -20, ArrowRight: 20 }[e.key]
    if (by) size(width + by)
  }
  addEventListener('resize', () => size(width, false))
  size(width, false)

  /* ---- list ---- */
  const mark = (dot: Dot) => {
    if (!dot) return null
    const e = el('span', 'st ' + dot)
    e.title = dot === 'ask' ? 'Waiting for your answer' : 'Working'
    e.setAttribute('role', 'img')
    e.setAttribute('aria-label', e.title)
    return e
  }
  function draw(next: Look) {
    look = next
    const groups = folders(next.sessions).map(f => ({ ...f, off: folded.has(f.dir ?? ''), dots: f.sessions.map(s => next.dot(s.id)) }))
    // Text arrives many times a second, but the list seldom changes.
    const now = JSON.stringify([groups, next.current, next.note, next.failed])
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
      if (off) return [head]
      return [head, ...sessions.map((s, i) => {
        const open = button('nm', s.title, () => does.open(s.id))
        open.title = s.title
        open.dataset.key = s.id
        const on = s.id === next.current
        if (on) open.setAttribute('aria-current', 'page')
        return el('div', 'row' + (on ? ' on' : ''), open, mark(dots[i]!))
      })]
    })
    const note = next.note && el('p', 'c-dim', next.note)
    list.replaceChildren(...[note, next.failed && button('it', 'try again', does.retry), ...rows].filter(e => e instanceof HTMLElement))
    list.scrollTop = top
    if (focus) [...list.querySelectorAll<HTMLElement>('[data-key]')].find(e => e.dataset.key === focus)?.focus({ preventScroll: true })
  }
  return { element, edge, draw }
}
