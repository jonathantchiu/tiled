/** Rearranging chats by dragging their headers. */
const START = 6 // how far a press must move to become a drag
const MS = 180
const EASE = 'cubic-bezier(.2,.7,.2,1)'

export interface Places {
  pane: number[]
  divider: number[]
}

/** For every place the held pane could land in: where each pane, and by how much each divider, would move. */
export function plan(from: number, left: number[], width: number[]): Places[] {
  const gap = left.slice(1).map((x, i) => x - left[i]! - width[i]!)
  return left.map((_, to) => {
    const order = left.map((_, i) => i).filter(i => i !== from)
    order.splice(to, 0, from)
    const [pane, divider]: [number[], number[]] = [[], []]
    let x = left[0]!
    order.forEach((p, k) => {
      pane[p] = x
      x += width[p]!
      if (k < order.length - 1) {
        divider[k] = x - left[k]! - width[k]!
        x += gap[k]!
      }
    })
    return { pane, divider }
  })
}

/** The place whose left edge is nearest. */
export const nearest = (plans: Places[], from: number, x: number): number =>
  plans.reduce((best, p, i) => (Math.abs(p.pane[from]! - x) < Math.abs(plans[best]!.pane[from]! - x) ? i : best), 0)

const slide = (e: HTMLElement, x: number) => (e.style.transform = x ? `translateX(${x}px)` : '')

export const calm = () => matchMedia('(prefers-reduced-motion: reduce)').matches

export function headerDrag(container: HTMLElement, get: {
  /** In the order they are seen. */
  panes(): HTMLElement[]
  dividers(): HTMLElement[]
  reorder(from: number, to: number): void
  minimize(index: number): void
}): void {
  interface Held {
    panes: HTMLElement[]
    dividers: HTMLElement[]
    from: number
    to: number
    left: number[]
    plans: Places[]
    settling: boolean
  }
  let press: { id: number; x: number; y: number; index: number; moved: boolean } | null = null
  let held: Held | null = null
  /** The panes of the last two presses, because a double click needs two that did not move. */
  let recent: { index: number; moved: boolean }[] = []

  const index = (target: EventTarget | null) => {
    const header = (target as Element).closest('header')
    return header && !(target as Element).closest('button') ? get.panes().indexOf(header.parentElement!) : -1
  }
  const ms = () => (calm() ? 0 : MS)

  function arrange(h: Held, to: number) {
    h.to = to
    const plan = h.plans[to]!
    h.panes.forEach((e, i) => i !== h.from && slide(e, plan.pane[i]! - h.left[i]!))
    h.dividers.forEach((e, k) => slide(e, plan.divider[k]!))
  }
  function lift(from: number) {
    const panes = get.panes()
    if (panes.length < 2 || held) return
    const dividers = get.dividers()
    const rects = panes.map(p => p.getBoundingClientRect())
    const left = rects.map(r => r.left)
    held = { panes, dividers, from, to: from, left, plans: plan(from, left, rects.map(r => r.width)), settling: false }
    container.classList.add('dragging')
    panes.forEach((e, i) => (e.style.transition = i === from ? `box-shadow ${ms()}ms` : `transform ${ms()}ms ${EASE}`))
    dividers.forEach(e => {
      e.style.transition = `transform ${ms()}ms ${EASE}, opacity ${ms()}ms`
      e.style.opacity = '0'
    })
    panes[from]!.classList.add('held', 'up')
  }
  /** A pane was opened or closed meanwhile. */
  const stale = (h: Held) => {
    const now = get.panes()
    return now.length !== h.panes.length || now.some((p, i) => p !== h.panes[i])
  }
  function clear(h: Held) {
    for (const e of [...h.panes, ...h.dividers]) {
      for (const p of ['transition', 'transform', 'opacity']) e.style.removeProperty(p)
      e.classList.remove('held', 'up')
    }
    container.classList.remove('dragging')
    held = null
  }
  function settle(h: Held, to: number) {
    if (stale(h)) return clear(h)
    const e = h.panes[h.from]!
    h.settling = true
    e.style.transition = `transform ${ms()}ms ${EASE}, box-shadow ${ms()}ms`
    e.classList.remove('up')
    arrange(h, to)
    slide(e, h.plans[to]!.pane[h.from]! - h.left[h.from]!)
    h.dividers.forEach(d => (d.style.opacity = '1'))
    const done = () => {
      const changed = to !== h.from && !stale(h)
      clear(h)
      if (changed) get.reorder(h.from, to)
    }
    if (ms()) setTimeout(done, ms() + 30)
    else done()
  }

  const move = (e: PointerEvent) => {
    if (!press || e.pointerId !== press.id) return
    if (!(e.buttons & 1)) return cancel(e) // released where the page could not see it
    if (!press.moved) {
      if (Math.hypot(e.clientX - press.x, e.clientY - press.y) < START) return
      press.moved = true
      recent.at(-1)!.moved = true
      lift(press.index)
    }
    if (!held || held.settling) return
    if (stale(held)) return clear(held)
    e.preventDefault()
    const h = held
    const at = (to: number) => h.plans[to]!.pane[h.from]!
    const x = Math.max(at(0), Math.min(at(h.panes.length - 1), h.left[h.from]! + e.clientX - press.x))
    slide(h.panes[h.from]!, x - h.left[h.from]!)
    const to = nearest(h.plans, h.from, x)
    if (to !== h.to) arrange(h, to)
  }
  const release = () => {
    press = null
    removeEventListener('pointermove', move)
    removeEventListener('pointerup', up)
    removeEventListener('pointercancel', cancel)
  }
  const up = (e: PointerEvent) => {
    if (!press || e.pointerId !== press.id) return
    if (held && !held.settling) settle(held, held.to)
    release()
  }
  const cancel = (e: PointerEvent) => {
    if (!press || e.pointerId !== press.id) return
    if (held && !held.settling) settle(held, held.from)
    release()
  }

  container.addEventListener('pointerdown', e => {
    if (press) release()
    const i = e.button === 0 && !e.ctrlKey && !held ? index(e.target) : -1
    recent = [...recent.slice(-1), { index: i, moved: false }]
    if (i < 0) return
    press = { id: e.pointerId, x: e.clientX, y: e.clientY, index: i, moved: false }
    addEventListener('pointermove', move)
    addEventListener('pointerup', up)
    addEventListener('pointercancel', cancel)
  })
  container.addEventListener('dblclick', e => {
    const i = index(e.target)
    if (i < 0 || held || recent.length < 2 || !recent.every(p => p.index === i && !p.moved)) return
    recent = []
    get.minimize(i)
  })
  addEventListener('keydown', e => {
    if (e.key !== 'Escape' || !held || held.settling) return
    e.preventDefault()
    e.stopPropagation()
    settle(held, held.from)
  }, true)
  container.addEventListener('keydown', e => {
    const step = { ArrowLeft: -1, ArrowRight: 1 }[e.key]
    if (!step || !e.altKey || e.ctrlKey || e.metaKey || e.shiftKey || !(e.target as Element).matches('header')) return
    const from = index(e.target)
    e.preventDefault()
    if (from < 0 || held || !get.panes()[from + step]) return
    get.reorder(from, from + step)
  })
}
