import type { Bridge } from './bridge.ts'
import { button, el } from './dom.ts'
import { closeMenus } from './menus.ts'
import type { Skill } from './types.ts'

/** What was typed after a "/" at the very start, while it is still one word. */
export const query = (text: string): string | null => /^\/(\S*)$/.exec(text)?.[1] ?? null

/** Names that start with it, then names that contain it, then descriptions that do. */
export function find(skills: Skill[], q: string): Skill[] {
  const word = q.toLowerCase()
  const rank = (s: Skill) => {
    const name = s.name.toLowerCase()
    return name.startsWith(word) ? 0 : name.includes(word) ? 1 : word.length > 2 && s.about.toLowerCase().includes(word) ? 2 : 3
  }
  return skills.map(s => ({ s, r: rank(s) })).filter(x => x.r < 3).sort((a, b) => a.r - b.r || a.s.name.localeCompare(b.s.name)).map(x => x.s)
}

/** "/name rest" for a skill that exists. */
export function typed(skills: Skill[], text: string): { name: string; rest: string } | null {
  const m = /^\/(\S+)\s([\s\S]*)$/.exec(text)
  const skill = m && skills.find(s => s.name.toLowerCase() === m[1]!.toLowerCase())
  return skill ? { name: skill.name, rest: m[2]! } : null
}

/** How much a skill adds, in words. */
export const size = (tokens: number) => (tokens < 1000 ? 'short' : `${Math.round(tokens / 1000)}k tokens`)

export interface Picker {
  /** Shows the chosen skill. Goes before the message box. */
  chip: HTMLElement
  skill(): string | null
  set(name: string | null): void
  /** Call when the text changed. */
  typed(): void
  /** True when the key was meant for the list. */
  key(e: KeyboardEvent): boolean
}

let last = 0

/** The list of skills that opens above a message box after "/". */
export function skillPicker(host: HTMLElement, box: HTMLTextAreaElement, bridge: Bridge, say: (text: string) => void): Picker {
  let skills: Skill[] = []
  let chosen: string | null = null
  let hits: Skill[] = []
  let at = 0
  let list: HTMLElement | null = null
  /** Escape closed the list for this text. */
  let closed = ''
  let open = false
  const id = `skills-${++last}`

  const chip = button('skill', '', () => {
    set(null)
    box.focus()
  })
  chip.hidden = true
  function set(name: string | null) {
    chosen = name
    chip.hidden = !name
    chip.replaceChildren('/' + name, el('span', '', '×'))
    chip.setAttribute('aria-label', `Remove the skill ${name}`)
  }
  function close() {
    list?.remove()
    list = null
    box.removeAttribute('aria-activedescendant')
  }
  function choose(name: string, rest = '') {
    set(name)
    box.value = rest
    close()
    box.focus()
    box.dispatchEvent(new Event('input'))
  }
  function show(q: string) {
    hits = find(skills, q)
    at = 0
    if (!hits.length) return close()
    if (!list?.isConnected) closeMenus()
    const rows = hits.map((s, i) => {
      const row = el('div', 'it', el('b', '', '/' + s.name), el('em', '', size(s.tokens)), el('span', '', s.about))
      row.id = `${id}-${i}`
      row.setAttribute('role', 'option')
      row.onpointermove = () => mark(i, false)
      // The message box keeps the focus.
      row.onpointerdown = e => e.preventDefault()
      row.onclick = () => choose(s.name)
      return row
    })
    const next = el('div', 'pop skills', ...rows)
    next.id = id
    next.setAttribute('role', 'listbox')
    next.setAttribute('aria-label', 'Skills')
    if (list?.isConnected) list.replaceWith(next)
    else host.append(next)
    list = next
    mark(0)
  }
  function mark(i: number, scroll = true) {
    if (!list) return
    list.children[at]?.classList.remove('on')
    at = i
    const row = list.children[i]!
    row.classList.add('on')
    if (scroll) row.scrollIntoView({ block: 'nearest' })
    box.setAttribute('aria-activedescendant', row.id)
  }
  async function look() {
    if (!box.value.startsWith('/')) {
      open = false
      return close()
    }
    if (!open) {
      open = true // read again each time a "/" is typed, so new skills show up
      try {
        skills = await bridge.skills()
      } catch {
        say('The skills could not be read.')
      }
    }
    const full = typed(skills, box.value)
    if (full) return choose(full.name, full.rest)
    const q = query(box.value)
    if (q === null || box.value === closed) return close()
    closed = ''
    show(q)
  }

  return {
    chip, set,
    skill: () => chosen,
    typed: () => void look(),
    key(e) {
      if (e.isComposing) return false
      if (e.key === 'Backspace' && chosen && !box.selectionStart && !box.selectionEnd) {
        set(null)
        return true
      }
      if (!list?.isConnected) return false
      const step = { ArrowUp: -1, ArrowDown: 1 }[e.key]
      if (step) mark((at + step + hits.length) % hits.length)
      else if ((e.key === 'Enter' && !e.shiftKey) || e.key === 'Tab') choose(hits[at]!.name)
      else if (e.key === 'Escape') {
        closed = box.value
        close()
      } else return false
      e.preventDefault()
      return true
    },
  }
}
