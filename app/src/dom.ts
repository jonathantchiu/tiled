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
