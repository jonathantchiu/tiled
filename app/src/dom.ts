import { format, type Node as Piece } from './format.ts'

type Child = Node | string | null | false

/** Makes an element. Text always goes in as text, never as HTML. */
export function el<K extends keyof HTMLElementTagNameMap>(tag: K, name = '', ...children: Child[]): HTMLElementTagNameMap[K] {
  const e = document.createElement(tag)
  if (name) e.className = name
  e.append(...children.filter(c => c !== null && c !== false))
  return e
}

export function button(name: string, text: Child, run: () => void): HTMLButtonElement {
  const b = el('button', name, text)
  b.type = 'button'
  b.onclick = run
  return b
}

/** The top of a chat. It can be dragged, so it is a place of its own for the keyboard too. */
export function paneHeader(close: () => void, ...content: Child[]): HTMLElement {
  const shut = button('close', '×', close)
  shut.setAttribute('aria-label', 'Close')
  shut.title = '⌘W'
  const header = el('header', '', ...content, shut)
  header.tabIndex = 0
  header.title = 'Drag to move, double-click to minimize'
  return header
}

/** Model output as page elements. Links open only through `open`. */
export function rich(text: string, open: (url: string) => void): HTMLElement[] {
  const build = (p: Piece): HTMLElement => {
    const e = el(p.tag, '', ...p.children.map(c => (typeof c === 'string' ? c : build(c))))
    if (p.start && e instanceof HTMLOListElement) e.start = p.start
    if (p.href) {
      // No href on the element, so a click can never load a page inside the app.
      const href = p.href
      e.setAttribute('role', 'link')
      e.tabIndex = 0
      e.title = href
      e.onclick = () => open(href)
      e.onkeydown = k => k.key === 'Enter' && open(href)
    }
    return e
  }
  return format(text).map(build)
}
