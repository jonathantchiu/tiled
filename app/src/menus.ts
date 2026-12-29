import { button, el } from './dom.ts'
import { MODELS, type Model } from './models.ts'
import type { Level } from './types.ts'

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

export interface Choice {
  model: Model
  level: Level
}

/** The button that shows and changes the model. `show` redraws it. */
export function modelPicker(host: HTMLElement, now: () => Choice, change: (c: Choice) => void): { element: HTMLElement; show(): void } {
  const label = el('span')
  const pick = button('pick', label, () => {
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
  pick.append(el('i', 'tri'))
  pick.setAttribute('aria-expanded', 'false')
  pick.setAttribute('aria-label', 'Model and thinking')
  const show = () => {
    const { model, level } = now()
    label.textContent = `${model.name} · ${level === 'high' ? 'thinks more' : 'thinks less'}`
  }
  show()
  return { element: pick, show }
}
