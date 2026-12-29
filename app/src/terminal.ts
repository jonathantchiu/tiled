import { FitAddon } from '@xterm/addon-fit'
import { Terminal, type ITheme } from '@xterm/xterm'
import '@xterm/xterm/css/xterm.css'
import type { Bridge } from './bridge.ts'
import { el } from './dom.ts'
import { ink, mix, type Theme } from './theme.ts'
import { explain, problemOf } from './state.ts'

/** The terminal's 16 colors, built from the app's own. */
export function colors(t: Theme): ITheme {
  const dark = ink(t.pane) === '#ffffff'
  const [red, yellow, magenta] = dark ? ['#ec7a72', '#e2c36b', '#c99be0'] : ['#b3261e', '#8a5a00', '#7a3fa8']
  const cyan = mix(t.ok, t.link, 0.5)
  const strong = (c: string) => mix(c, t.text, 0.3)
  return {
    background: t.pane, foreground: t.text, cursor: t.hot, cursorAccent: t.pane, selectionBackground: mix(t.pane, t.text, 0.28),
    black: mix(t.pane, t.text, dark ? 0.15 : 0.9), red, green: t.ok, yellow, blue: t.link, magenta, cyan, white: mix(t.text, t.pane, dark ? 0.15 : 0.7),
    brightBlack: mix(t.text, t.pane, 0.45), brightRed: strong(red!), brightGreen: t.hot, brightYellow: strong(yellow!),
    brightBlue: strong(t.link), brightMagenta: strong(magenta!), brightCyan: strong(cyan), brightWhite: t.text,
  }
}

/** Sends pieces of text one after the other, and what gathers meanwhile in one go. */
export function inOrder(send: (text: string) => Promise<void>): (text: string) => void {
  let [waiting, sending] = ['', false]
  return async text => {
    waiting += text
    if (sending) return
    sending = true
    while (waiting) {
      const next = waiting
      waiting = ''
      await send(next).catch(() => {})
    }
    sending = false
  }
}

interface One {
  element: HTMLElement
  term: Terminal
  fit(): void
}

export interface Terminals {
  element: HTMLElement
  /** One terminal for each folder. It goes on running while another is shown. */
  show(dir: string | null): void
  paint(theme: Theme): void
}

export function terminalPane(bridge: Bridge, theme: Theme): Terminals {
  const all = new Map<string | null, One>()
  let now: One | null = null
  let look = colors(theme)
  const place = el('div', 'term') // 'terminal' is a class of the library's own
  const element = el('section', 'tile terminal-pane', el('h2', '', 'terminal'), place)
  element.setAttribute('aria-label', 'Terminal')

  function make(dir: string | null): One {
    const element = el('div')
    place.append(element)
    const term = new Terminal({
      theme: look, fontFamily: "'Sometype Mono', Menlo, monospace", fontSize: 13, fontWeight: 500, fontWeightBold: 500, lineHeight: 1.25,
      cursorBlink: false, scrollback: 5000, allowTransparency: false,
      linkHandler: { activate: (_, url) => void bridge.openLink(url).catch(() => {}) },
    })
    const fitter = new FitAddon()
    term.loadAddon(fitter)
    term.open(element)
    const fit = () => {
      if (element.clientWidth > 20 && element.clientHeight > 20) fitter.fit()
    }
    fit()

    let id: number | null = null
    let ended = true
    let early = 0
    async function start() {
      ended = false
      ;[id, early] = [null, 0]
      try {
        const made = await bridge.openTerminal(dir, term.cols, term.rows, data => {
          if (!data) {
            ;[ended, id] = [true, null]
            return term.write('\r\n\x1b[2m[ended, press Return to start again]\x1b[0m\r\n')
          }
          const n = data.byteLength
          term.write(new Uint8Array(data), () => {
            if (id === null) early += n
            else void bridge.terminalDrawn(id, n)
          })
        })
        if (ended) return
        id = made
        if (early) void bridge.terminalDrawn(id, early)
        void bridge.resizeTerminal(id, term.cols, term.rows)
      } catch (e) {
        ended = true
        term.write(`${explain(problemOf(e), '').text}\r\n\x1b[2m[press Return to try again]\x1b[0m\r\n`)
      }
    }
    const type = inOrder(async text => {
      if (id !== null) await bridge.typeInTerminal(id, text)
    })
    term.onData(text => {
      if (!ended) type(text)
      else if (text === '\r') void start()
    })
    term.onResize(({ cols, rows }) => void (id !== null && bridge.resizeTerminal(id, cols, rows)))
    term.attachCustomKeyEventHandler(e => {
      if (!e.metaKey) return true
      if (e.type === 'keydown' && e.key === 'k') term.clear()
      return false // the app's own shortcuts
    })
    void start()
    return { element, term, fit }
  }

  let planned = 0
  new ResizeObserver(() => {
    cancelAnimationFrame(planned)
    planned = requestAnimationFrame(() => now?.fit())
  }).observe(place)

  return {
    element,
    show(dir) {
      const next = all.get(dir) ?? make(dir)
      if (next === now) return
      all.set(dir, next)
      now = next
      for (const one of all.values()) one.element.hidden = one !== now
      now.fit()
    },
    paint(theme) {
      look = colors(theme)
      for (const one of all.values()) one.term.options.theme = look
    },
  }
}
