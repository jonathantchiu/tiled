/** A piece of formatted text. Never turned into HTML text: the page builds elements from it. */
export interface Node {
  tag: 'p' | 'pre' | 'ul' | 'ol' | 'li' | 'h4' | 'strong' | 'em' | 'code' | 'a'
  children: (Node | string)[]
  href?: string
  /** The first number of a numbered list. */
  start?: number
}

const LINK = /\[([^[\]\n]+)\]\((https?:\/\/[^\s()]+)\)/y
const ADDRESS = /https?:\/\/[^\s<>"'`)\]]+/y
const ITEM = /^(\s*)(?:[-*•]|(\d+)[.)])\s+(\S.*)$/

function inline(text: string): (Node | string)[] {
  const out: (Node | string)[] = []
  let plain = ''
  const add = (node: Node) => {
    if (plain) out.push(plain)
    plain = ''
    out.push(node)
  }
  const missing = new Set<string>() // marks with no partner further on
  /** The text between a mark at `i` and its partner, if that makes sense as formatting. */
  const between = (mark: string, i: number, tight: boolean) => {
    if (missing.has(mark) || !text.startsWith(mark, i)) return null
    const from = i + mark.length
    const to = text.indexOf(mark, from)
    if (to < 0) missing.add(mark)
    const inner = to < 0 ? '' : text.slice(from, to)
    return inner && !(tight && /^\s|\s$/.test(inner)) ? inner : null
  }
  for (let i = 0; i < text.length; ) {
    let inner
    if ((inner = between('`', i, false))) {
      add({ tag: 'code', children: [inner] })
      i += inner.length + 2
    } else if ((inner = between('**', i, true))) {
      add({ tag: 'strong', children: inline(inner) })
      i += inner.length + 4
    } else if (text.startsWith('**', i)) {
      plain += '**'
      i += 2
    } else if ((inner = between('*', i, true))) {
      add({ tag: 'em', children: [inner] })
      i += inner.length + 2
    } else if (text[i] === '[' && ((LINK.lastIndex = i), (inner = LINK.exec(text)))) {
      const [whole, label = '', href = ''] = inner
      add({ tag: 'a', href, children: [label === href ? label : `${label} (${href})`] })
      i += whole.length
    } else if (text[i] === 'h' && ((ADDRESS.lastIndex = i), (inner = ADDRESS.exec(text)))) {
      const href = inner[0].replace(/[.,;:!?]+$/, '')
      add({ tag: 'a', href, children: [href] })
      i += href.length
    } else plain += text[i++]
  }
  if (plain) out.push(plain)
  return out
}

/** Bold, lists, headings, links and code. Everything else stays exactly as the model wrote it. */
export function format(text: string): Node[] {
  const out: Node[] = []
  const lines = text.split('\n')
  for (let i = 0; i < lines.length; ) {
    const line = lines[i]!
    const take = (fits: (l: string) => boolean) => {
      const from = i
      while (i < lines.length && fits(lines[i]!)) i++
      return lines.slice(from, i)
    }
    if (!line.trim()) i++
    else if (/^\s*```/.test(line)) {
      i++
      const code = take(l => !/^\s*```\s*$/.test(l))
      i++
      out.push({ tag: 'pre', children: [code.join('\n')] })
    } else if (line.startsWith('|')) out.push({ tag: 'pre', children: [take(l => l.startsWith('|')).join('\n')] })
    else if (/^#{1,6}\s+\S/.test(line)) {
      out.push({ tag: 'h4', children: inline(line.replace(/^#+\s+/, '')) })
      i++
    } else if (ITEM.test(line)) {
      const number = ITEM.exec(line)![2]
      const items = take(l => ITEM.test(l) && !ITEM.exec(l)![2] === !number)
      const children = items.map(l => {
        const [, indent = '', , rest = ''] = ITEM.exec(l)!
        return { tag: 'li', children: inline(indent + rest) } as Node
      })
      out.push(number ? { tag: 'ol', start: Number(number), children } : { tag: 'ul', children })
    } else {
      const rest = take(l => !!l.trim() && !/^\s*```/.test(l) && !l.startsWith('|') && !/^#{1,6}\s+\S/.test(l) && !ITEM.test(l))
      out.push({ tag: 'p', children: inline(rest.join('\n')) })
    }
  }
  return out
}
