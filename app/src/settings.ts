import type { Bridge } from './bridge.ts'
import { button, el } from './dom.ts'
import { explain, problemOf } from './state.ts'
import { PALETTES, repaint, type Color, type Look, type Theme } from './theme.ts'

const COLORS: [Color, string][] = [
  ['bg', 'behind'], ['pane', 'panes'], ['text', 'text'], ['hot', 'highlight'], ['ok', 'model and allow'], ['link', 'links and commands'],
]

/** Colors, gaps and corners. Every change shows at once and is saved in theme.json. */
export function settingsPage(bridge: Bridge, look: Look, say: (text: string) => void, close: () => void): HTMLElement {
  let theme = look.now()
  let timer = 0
  let changes = 0

  function set(next: Theme) {
    theme = next
    look.preview(theme)
    draw()
    clearTimeout(timer)
    timer = window.setTimeout(save, 300)
  }
  async function save() {
    const mine = ++changes
    try {
      await bridge.saveTheme(theme)
    } catch (e) {
      say(explain(problemOf(e), '').text)
    }
    // The file's watcher answers with the same theme a moment later. An older one must not come in between.
    setTimeout(() => mine === changes && look.release(), 400)
  }

  const palettes = el('div', 'palettes')
  const pickers = COLORS.map(([key, name]) => {
    const input = el('input')
    input.type = 'color'
    input.oninput = () => set(repaint(theme, key, input.value))
    return { key, input, row: el('label', 'ln', name, input) }
  })
  const slider = (key: 'gap' | 'corner', name: string, min: number, max: number) => {
    const input = el('input')
    Object.assign(input, { type: 'range', min: String(min), max: String(max) })
    input.oninput = () => set({ ...theme, name: 'Custom', [key]: Number(input.value) })
    return { key, input, row: el('label', 'ln', name, input) }
  }
  const sliders = [slider('gap', 'gaps', 4, 28), slider('corner', 'corners', 0, 22)]

  function draw() {
    const same = (t: (typeof PALETTES)[number]) => COLORS.every(([key]) => t[key] === theme[key])
    palettes.replaceChildren(...PALETTES.map(p => {
      const swatch = el('span', 'swatch', ...[p.bg, p.pane, p.hot].map(color => {
        const i = el('i')
        i.style.background = color
        return i
      }))
      const b = button('it', swatch, () => set({ ...theme, ...p }))
      b.append(p.name)
      b.setAttribute('aria-pressed', String(same(p)))
      b.classList.toggle('on', same(p))
      return b
    }))
    for (const { key, input } of pickers) input.value = theme[key]
    for (const { key, input } of sliders) input.value = String(theme[key])
  }
  draw()
  look.onChange(t => {
    theme = t
    if (element.isConnected) draw()
  })

  const shut = button('', '×', close)
  shut.setAttribute('aria-label', 'Close settings')
  const element = el('section', 'tile settings', el('h2', '', 'look', shut), palettes, el('hr'), ...pickers.map(p => p.row), el('hr'), ...sliders.map(s => s.row),
    el('p', 'c-dim', 'Saved in ~/.config/tiled/theme.json. You can also edit that file.'))
  element.setAttribute('aria-label', 'Settings')
  return element
}
