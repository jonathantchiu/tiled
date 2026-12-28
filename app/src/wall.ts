/** The contour lines behind the panes. */
export function wall(): SVGSVGElement {
  const make = <K extends keyof SVGElementTagNameMap>(tag: K, values: Record<string, string>) => {
    const e = document.createElementNS('http://www.w3.org/2000/svg', tag)
    for (const [k, v] of Object.entries(values)) e.setAttribute(k, v)
    return e
  }
  const svg = make('svg', { class: 'wall', viewBox: '0 0 1440 900', preserveAspectRatio: 'xMidYMid slice', fill: 'none', 'stroke-width': '2', 'aria-hidden': 'true' })
  for (let ring = 1; ring < 15; ring++) {
    let d = ''
    for (let a = 0; a <= 360; a += 6) {
      const t = (a * Math.PI) / 180
      const r = ring * 62 * (1 + 0.16 * Math.sin(3 * t + ring * 0.35) + 0.1 * Math.cos(5 * t - ring * 0.2))
      d += `${a ? 'L' : 'M'}${(930 + r * 1.25 * Math.cos(t)).toFixed(0)} ${(420 + r * 0.85 * Math.sin(t)).toFixed(0)}`
    }
    svg.append(make('path', { d: d + 'Z' }))
  }
  return svg
}
