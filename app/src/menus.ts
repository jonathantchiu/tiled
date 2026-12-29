import { button, el } from './dom.ts'
import { MODELS, type Model } from './models.ts'
import type { Level, Mode } from './types.ts'

export function closeMenus(): void {
  document.querySelectorAll('.pop').forEach(p => p.remove())
  document.querySelectorAll('[data-menu][aria-expanded=true]').forEach(b => b.setAttribute('aria-expanded', 'false'))
}

/** Opens a menu that belongs to the button `from`, or closes it when it was open. */
export function menu(host: HTMLElement, from: HTMLElement, side: string, ...content: HTMLElement[]): HTMLElement | null {
  const wasOpen = from.getAttribute('aria-expanded') === 'true'
  closeMenus()
  if (wasOpen) return null
  const p = el('div', 'pop ' + side, ...content)
  host.append(p)
  from.dataset.menu = ''
  from.setAttribute('aria-expanded', 'true')
  p.querySelector('button')?.focus({ preventScroll: true })
  return p
}

/** The text on a footer button, and a shorter one for narrow chats. */
function labels(): { elements: HTMLElement[]; set(long: string, brief: string): void } {
  const elements = [el('span', 'long'), el('span', 'brief')]
  return { elements, set: (...texts) => elements.forEach((e, i) => (e.textContent = texts[i]!)) }
}

export interface Choice {
  model: Model
  level: Level
}

/** The button that shows and changes the model. `show` redraws it. */
export function modelPicker(host: HTMLElement, now: () => Choice, change: (c: Choice) => void): { element: HTMLElement; show(): void } {
  const label = labels()
  const pick = button('pick', null, () => {
    const { model, level } = now()
    const item = (on: boolean, text: string, about: string, to: Choice) => {
      const b = button('it' + (on ? ' on' : ''), text, () => {
        closeMenus()
        change(to)
      })
      b.setAttribute('aria-pressed', String(on))
      b.append(el('span', '', about))
      return b
    }
    menu(host, pick, 'l',
      ...MODELS.map(m => item(m === model, m.name, m.about, { model: m, level })),
      el('hr'),
      item(level === 'low', 'think less', 'answers sooner', { model, level: 'low' }),
      item(level === 'high', 'think more', 'better for files and code', { model, level: 'high' }))
  })
  pick.append(...label.elements, el('i', 'tri'))
  pick.setAttribute('aria-expanded', 'false')
  pick.setAttribute('aria-label', 'Model and thinking')
  const show = () => {
    const { model, level } = now()
    label.set(`${model.name} · ${level === 'high' ? 'thinks more' : 'thinks less'}`, model.short)
  }
  show()
  return { element: pick, show }
}

const MODES: Record<Mode, readonly [string, string]> = { ask: ['asks first', 'asks'], edits: ['allows edits', 'edits'], safe: ['allows safe actions', 'safe'], bypass: ['bypasses permissions', 'bypass'] }

/** The button that shows and changes what a chat may do. Without a mode, the chat has no tools and can be given some. */
export function accessPicker(host: HTMLElement, now: () => Mode | null, does: { set(mode: Mode): void; whole(): void; folder(): void; /** Undo works, so edits can be allowed all at once. */ edits(): boolean }): { element: HTMLElement; show(): void } {
  const label = labels()
  const pick = button('pick access', null, () => {
    const mode = now()
    const item = (text: string, about: string, run: () => void, on?: boolean) => {
      const b = button('it' + (on ? ' on' : ''), text, () => {
        closeMenus()
        run()
      })
      if (on !== undefined) b.setAttribute('aria-pressed', String(on))
      b.append(el('span', '', about))
      return b
    }
    const choice = (to: Mode, text: string, about: string) => item(text, about, () => does.set(to), to === mode)
    const pop = menu(host, pick, 'l', ...(mode ? [
      choice('ask', 'ask first', 'before it changes or runs anything'),
      ...(does.edits() ? [choice('edits', 'allow edits', 'changes files in its folder, asks for commands')] : []),
      choice('safe', 'allow safe actions', 'makes, copies and moves files and looks things up, anywhere on this Mac. Asks before it deletes, overwrites, runs programs or opens private files.'),
      choice('bypass', 'bypass permissions', 'changes, deletes and runs anything on this Mac without asking. ' + (does.edits() ? 'Undo covers only its folder.' : 'There is no undo.')),
    ] : [
      el('p', '', 'This chat cannot open files or run commands.'),
      item('use the whole Mac', 'asks before it changes or runs anything', does.whole),
      item('choose a folder', 'works in that folder', does.folder),
    ]))
    if (pop) pop.style.left = Math.max(8, Math.min(pick.offsetLeft, host.clientWidth - pop.offsetWidth - 8)) + 'px'
  })
  pick.append(...label.elements, el('i', 'tri'))
  pick.setAttribute('aria-expanded', 'false')
  pick.setAttribute('aria-label', 'What this chat may do')
  const show = () => {
    const mode = now()
    label.set(...(mode ? MODES[mode] : ['no access to files', 'chat'] as const))
    pick.classList.toggle('free', mode === 'bypass')
  }
  show()
  return { element: pick, show }
}
