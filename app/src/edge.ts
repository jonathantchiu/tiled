import { el } from './dom.ts'

/** A line between two parts that can be dragged, and moved with the arrow keys. */
export function edge(name: string, does: {
  /** Called when dragging begins. The result gets the distance from there. */
  grab(): (dx: number) => void
  step(by: number): void
  reset(): void
}): HTMLElement {
  const e = el('div', 'gut')
  e.tabIndex = 0
  for (const [key, value] of Object.entries({ role: 'separator', 'aria-label': name, 'aria-orientation': 'vertical' })) e.setAttribute(key, value)
  e.onpointerdown = down => {
    if (down.button !== 0) return
    down.preventDefault()
    e.setPointerCapture(down.pointerId)
    const move = does.grab()
    document.body.classList.add('sizing')
    e.onpointermove = m => move(m.clientX - down.clientX)
  }
  e.onpointerup = e.onpointercancel = e.onlostpointercapture = () => {
    e.onpointermove = null
    document.body.classList.remove('sizing')
  }
  e.ondblclick = does.reset
  e.onkeydown = k => {
    const by = { ArrowLeft: -20, ArrowRight: 20 }[k.key]
    if (!by || k.altKey || k.metaKey) return
    k.preventDefault()
    does.step(by)
  }
  return e
}
