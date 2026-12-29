export type Color = 'bg' | 'pane' | 'text' | 'hot' | 'ok' | 'link'
export interface Theme {
  name: string
  bg: string
  pane: string
  text: string
  hot: string
  ok: string
  link: string
  gap: number
  corner: number
}

const brightness = (hex: string) => {
  const [r = 0, g = 0, b = 0] = [1, 3, 5]
    .map(i => parseInt(hex.slice(i, i + 2), 16) / 255)
    .map(v => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4))
  return 0.2126 * r + 0.7152 * g + 0.0722 * b
}

/** The text color that stays readable on a given background. */
export const ink = (hex: string): '#14191b' | '#ffffff' => (brightness(hex) > 0.3 ? '#14191b' : '#ffffff')

export function applyTheme(t: Theme, style: Pick<CSSStyleDeclaration, 'setProperty'>): void {
  for (const key of ['bg', 'pane', 'text', 'hot', 'ok', 'link'] as const) style.setProperty('--' + key, t[key])
  style.setProperty('--on-hot', ink(t.hot))
  style.setProperty('--on-ok', ink(t.ok))
  style.setProperty('--gap', t.gap + 'px')
  style.setProperty('--rad', t.corner + 'px')
}

/** Part of the way from one color to another. */
export function mix(from: string, to: string, part: number): string {
  const at = (hex: string, i: number) => parseInt(hex.slice(i, i + 2), 16)
  return '#' + [1, 3, 5].map(i => Math.round(at(from, i) + (at(to, i) - at(from, i)) * part).toString(16).padStart(2, '0')).join('')
}

export const PALETTES = [
  { name: 'Signal', bg: '#162331', pane: '#142333', text: '#dce7f0', hot: '#4bf90b', ok: '#7fcfb6', link: '#8dbcf5' },
  { name: 'Forest', bg: '#22332d', pane: '#17231f', text: '#dbe3d4', hot: '#f0ae78', ok: '#a5c78f', link: '#93bfd0' },
  { name: 'Harbor', bg: '#27405a', pane: '#152536', text: '#dce7f0', hot: '#ffd166', ok: '#7fcfb6', link: '#8dbcf5' },
  { name: 'Ember', bg: '#4a2a22', pane: '#271815', text: '#f3e2d6', hot: '#ff8157', ok: '#e6c468', link: '#e5a3b0' },
  { name: 'Plum', bg: '#46324f', pane: '#271c2e', text: '#ecdff0', hot: '#f59ab9', ok: '#bdd58c', link: '#a3c3f0' },
  { name: 'Graphite', bg: '#46494c', pane: '#1f2123', text: '#e4e5e3', hot: '#f3f3ef', ok: '#b9bdb9', link: '#9da6ad' },
  { name: 'Daylight', bg: '#b5c6c4', pane: '#f4f7f6', text: '#22302f', hot: '#b93d18', ok: '#2f7a4d', link: '#23669c' },
  { name: 'Blueprint', bg: '#2450a8', pane: '#e9effb', text: '#152a55', hot: '#c4285c', ok: '#0a6f63', link: '#7a3fa8' },
] as const satisfies readonly (Record<Color, string> & { name: string })[]

const isDark = (hex: string) => brightness(hex) < 0.2

/** Changes one color. When the panes turn from dark to light, or back, the text on them must follow to stay readable. */
export function repaint(t: Theme, key: Color, value: string): Theme {
  const next = { ...t, name: 'Custom', [key]: value }
  if (key !== 'pane' || isDark(value) === brightness(t.text) > 0.3) return next
  const { text, ok, link } = PALETTES.find(p => p.name === (isDark(value) ? 'Forest' : 'Daylight'))!
  return { ...next, text, ok, link }
}

/** The theme on screen, for the parts that need to know it. */
export interface Look {
  now(): Theme
  /** Shows a theme that is not saved yet. What the file says is ignored until `release`. */
  preview(theme: Theme): void
  release(): void
  onChange(run: (theme: Theme) => void): void
}
