import type { Bridge } from './bridge.ts'
import { button, el } from './dom.ts'
import { filesPane } from './files.ts'
import type { Terminals } from './terminal.ts'
import type { Theme } from './theme.ts'
import type { Change } from './types.ts'

export interface Shown {
  dir: string | null
  name: string
  changes: Change[]
}
export interface Side {
  element: HTMLElement
  show(what: Shown): void
  fold(shut: boolean): void
  refresh(): void
  paint(theme: Theme): void
}

/** Files and terminal of the active chat's folder, or two narrow tabs. */
export function sidePane(bridge: Bridge, theme: Theme, say: (text: string) => void, toggle: () => void): Side {
  const files = filesPane(bridge, say, button('', 'hide', toggle))
  const full = el('div', 'full', files.element)
  const strip = el('div', 'strip', button('tile', 'files', toggle), button('tile', 'terminal', toggle))
  const element = el('aside', 'side', full, strip)
  element.setAttribute('aria-label', 'Files and terminal')
  let terminal: Terminals | null = null
  let loading = false
  let now: Shown = { dir: null, name: '', changes: [] }
  let shut = true

  async function draw() {
    full.hidden = shut
    strip.hidden = !shut
    if (shut) return
    files.show(now.dir, now.name, now.changes)
    if (!terminal && !loading) {
      loading = true
      // Loaded only when it is wanted. Without its font first, the letters would get the wrong width.
      const [{ terminalPane }] = await Promise.all([import('./terminal.ts'), document.fonts.load("500 13px 'Sometype Mono'")])
      terminal = terminalPane(bridge, theme)
      full.append(terminal.element)
    }
    if (!shut) terminal?.show(now.dir)
  }
  return {
    element,
    show(what) {
      now = what
      void draw()
    },
    fold(next) {
      if (next === shut && element.isConnected && (full.hidden || strip.hidden)) return
      shut = next
      void draw()
      if (!shut) files.refresh()
    },
    refresh: () => void (!shut && !document.hidden && files.refresh()),
    paint(next) {
      theme = next
      terminal?.paint(next)
    },
  }
}
