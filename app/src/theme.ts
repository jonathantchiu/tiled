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
