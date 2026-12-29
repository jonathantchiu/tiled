/**
 * Sucks a chat into its row in the sidebar, or pours it back out.
 * The chat is copied into thin upright strips. On every frame each strip is stretched so that the edges form a curve.
 */
import { calm } from './drag.ts'

const STRIP = 14 // about how wide a strip is
const OVERLAP = 3 // extra width on the right of each strip, which hides the seams
export const DURATION = 230

const clamp = (v: number, a = 0, b = 1) => Math.min(b, Math.max(a, v))
const lerp = (a: number, b: number, t: number) => a + (b - a) * t
const smooth = (t: number) => t * t * (3 - 2 * t)

export interface Box {
  left: number
  top: number
  right: number
  bottom: number
}

/** Where the edges of the strips are. t = 0 is the chat at rest, t = 1 is all of it inside the row. */
export function curve(cuts: number[], box: Box, row: Box, t: number): { x: number; top: number; bottom: number }[] {
  const width = box.right - box.left
  const mouth = row.right - Math.min(70, (row.right - row.left) * 0.4)
  const bend = smooth(clamp(t / 0.5))
  const [lead, lag] = [0.1, 0.32] // pinches first, then the near edge goes before the far one
  return cuts.map(cut => {
    const q = clamp((t - lead - (lag * cut) / width) / (1 - lead - lag))
    const x = lerp(box.left + cut, mouth, q * q)
    const s = bend * smooth(clamp((box.right - x) / (box.right - row.right)))
    const taper = clamp((row.right - x) / (row.right - mouth)) * (row.bottom - row.top) * 0.3 * bend
    return { x, top: lerp(box.top, row.top + 3, s) + taper, bottom: lerp(box.bottom, row.bottom - 3, s) - taper }
  })
}

type Edge = ReturnType<typeof curve>[number]

/** Stretches a box so that its left and right sides land on two upright edges. */
export function stretch(w: number, h: number, a: Edge, b: Edge): string {
  const height = a.bottom - a.top
  const q = height / (b.bottom - b.top)
  return `matrix3d(${(b.x * q - a.x) / w},${(b.top * q - a.top) / w},0,${(q - 1) / w},0,${height / h},0,0,0,0,1,0,${a.x},${a.top},0,1)`
}

/** A picture of the chat as it looks now, with only the messages that can be seen. A long chat would be too slow to copy. */
function picture(pane: HTMLElement): HTMLElement {
  const rect = pane.getBoundingClientRect()
  const copy = pane.cloneNode(true) as HTMLElement
  const from = [pane, ...pane.querySelectorAll<HTMLElement>('*')]
  const to = [copy, ...copy.querySelectorAll<HTMLElement>('*')]
  const drop: Element[] = []
  from.forEach((a, i) => {
    const b = to[i]!
    if (a instanceof HTMLTextAreaElement) (b as HTMLTextAreaElement).value = a.value
    if (a instanceof HTMLInputElement) (b as HTMLInputElement).value = a.value
    if (!a.scrollTop || a instanceof HTMLTextAreaElement) return
    // The copy is not scrolled. What was scrolled away is left out, and the rest moves to where it was.
    const [view, style] = [a.getBoundingClientRect(), getComputedStyle(a)]
    b.style.overflow = 'hidden'
    let first = true
    ;[...a.children].forEach((child, n) => {
      const r = child.getBoundingClientRect()
      const part = b.children[n] as HTMLElement
      if (r.bottom < view.top || r.top > view.bottom) return drop.push(part)
      if (first) part.style.marginTop = r.top - view.top - parseFloat(style.paddingTop) - parseFloat(style.borderTopWidth) + 'px'
      first = false
    })
  })
  // Without scrolling, the messages below the visible part are still there.
  from.forEach((a, i) => {
    if (a.scrollTop || a.scrollHeight <= a.clientHeight || !a.classList.contains('log')) return
    const view = a.getBoundingClientRect()
    ;[...a.children].forEach((child, n) => child.getBoundingClientRect().top > view.bottom && drop.push(to[i]!.children[n]!))
  })
  drop.forEach(e => e.remove())
  Object.assign(copy.style, {
    position: 'absolute', top: '0', margin: '0', flex: 'none', order: '0', width: rect.width + 'px', height: rect.height + 'px',
    minWidth: '0', visibility: 'visible', transform: 'none', transition: 'none',
  })
  return copy
}

/** Leaves the chat invisible, unless it is poured out. The caller then removes it. */
export function genie(pane: HTMLElement, target: HTMLElement | null, host: HTMLElement, out: boolean, duration = DURATION): Promise<void> {
  return new Promise(resolve => {
    const box = pane.getBoundingClientRect()
    let row: Box | null = target?.isConnected ? target.getBoundingClientRect() : null
    const list = target?.parentElement?.getBoundingClientRect()
    if (row && list) {
      // The row may be scrolled out of its list. Then the chat goes to the nearest edge.
      const height = row.bottom - row.top
      const top = clamp(row.top, list.top, Math.max(list.top, list.bottom - height))
      row = { left: row.left, right: row.right, top, bottom: top + height }
    }
    if (calm() || !row || row.right >= box.left + 1 || !box.width || !box.height) {
      pane.style.visibility = out ? '' : 'hidden'
      return resolve()
    }

    const n = clamp(Math.round(box.width / STRIP), 20, 60)
    const cuts = Array.from({ length: n + 1 }, (_, i) => Math.round((box.width * i) / n))
    const style = getComputedStyle(pane)
    const corner = parseFloat(style.borderTopLeftRadius) || 0
    const over = document.createElement('div')
    over.className = 'genie'
    over.inert = true
    over.setAttribute('aria-hidden', 'true')
    const still = picture(pane)
    const strip = (width: number) => {
      const e = document.createElement('div')
      Object.assign(e.style, { width: width + 'px', height: box.height + 'px' })
      return e
    }
    const strips = cuts.slice(0, -1).map((x, i) => {
      const w = cuts[i + 1]! - x
      const wide = Math.min(w + OVERLAP, box.width - x)
      const front = strip(wide)
      const copy = still.cloneNode(true) as HTMLElement
      copy.style.left = -x + 'px'
      front.append(copy)
      // The outline gets thin where a strip is squeezed, so a plain one behind keeps it visible.
      const back = x >= corner && cuts[i + 1]! <= box.width - corner ? strip(wide) : null
      if (back) back.style.background = style.borderTopColor
      return { w, front, back }
    })
    over.append(...strips.flatMap(s => (s.back ? [s.back] : [])), ...strips.map(s => s.front))
    host.append(over)

    const draw = (t: number) => {
      const edges = curve(cuts, box, row!, t)
      const rim = 1.5 * smooth(clamp(t / 0.5))
      const wider = (e: Edge): Edge => ({ x: e.x, top: e.top - rim, bottom: e.bottom + rim })
      strips.forEach(({ w, front, back }, i) => {
        const [a, b] = [edges[i]!, edges[i + 1]!]
        const gone = b.x - a.x < 0.02
        front.style.transform = gone ? 'scale(0)' : stretch(w, box.height, a, b)
        if (back) back.style.transform = gone ? 'scale(0)' : stretch(w, box.height, wider(a), wider(b))
      })
    }
    draw(out ? 1 : 0)
    pane.style.visibility = 'hidden'

    let [start, frames, done] = [0, 0, false]
    const finish = () => {
      if (done) return
      done = true
      if (out) pane.style.visibility = ''
      over.remove()
      resolve()
    }
    const step = (now: number) => {
      if (done) return
      // Begins on the second frame, so that making the strips does not eat into the motion.
      if (++frames === 2) start = now
      const p = start ? clamp((now - start) / duration) : 0
      if (p >= 1) return finish()
      draw(out ? 1 - p : p)
      requestAnimationFrame(step)
    }
    requestAnimationFrame(step)
    setTimeout(finish, duration + 500) // a hidden window gets no frames
  })
}
