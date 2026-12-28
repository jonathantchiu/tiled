import test from 'node:test'
import assert from 'node:assert/strict'
import { format, type Node } from '../src/format.ts'

const flat = (n: Node | string): string => (typeof n === 'string' ? n : n.children.map(flat).join(''))
const tags = (list: (Node | string)[]): string[] => list.flatMap(n => (typeof n === 'string' ? [] : [n.tag, ...tags(n.children)]))
const shape = (n: Node | string): unknown => (typeof n === 'string' ? n : [n.tag, ...n.children.map(shape)])

test('model output is text', () => {
  const nasty = '<img src=x onerror=alert(1)> **<script>alert(2)</script>** `<b>`\n\n```html\n<iframe src=y>\n```'
  const out = format(nasty)
  assert.deepEqual([...new Set(tags(out))].sort(), ['code', 'p', 'pre', 'strong'])
  assert.equal(flat(out[0]!), '<img src=x onerror=alert(1)> <script>alert(2)</script> <b>')
  assert.equal(flat(out[1]!), '<iframe src=y>')
})

test('bold, code and lists', () => {
  assert.deepEqual(format('a **b** `c**d**` *e*').map(shape), [['p', 'a ', ['strong', 'b'], ' ', ['code', 'c**d**'], ' ', ['em', 'e']]])
  assert.deepEqual(format('Files:\n- one\n- **two**\n\n1. x\n2. y').map(shape), [
    ['p', 'Files:'], ['ul', ['li', 'one'], ['li', ['strong', 'two']]], ['ol', ['li', 'x'], ['li', 'y']],
  ])
  assert.deepEqual(format('## Title\ntext').map(shape), [['h4', 'Title'], ['p', 'text']])
})

test('things that only look like formatting stay as they are', () => {
  for (const s of ['2 * 3 * 4', 'snake_case_name', '**open', '`open', 'a - b', '5. ', 'C:\\*.txt and *.md'])
    assert.deepEqual(format(s).map(shape), [['p', s]], s)
})

test('an unfinished code block is already one', () => {
  assert.deepEqual(format('look:\n```js\nconst a = 1\n\n- b').map(shape), [['p', 'look:'], ['pre', 'const a = 1\n\n- b']])
})

test('tables keep their lines', () => {
  assert.deepEqual(format('| a | b |\n|---|---|\n| 1 | 2 |').map(shape), [['pre', '| a | b |\n|---|---|\n| 1 | 2 |']])
})

test('line breaks and nested lists are kept', () => {
  assert.deepEqual(format('one\ntwo').map(shape), [['p', 'one\ntwo']])
  assert.deepEqual(format('- a\n  - b\n- c').map(shape), [['ul', ['li', 'a'], ['li', '  b'], ['li', 'c']]])
})

test('only web links are links', () => {
  const links = (s: string) => format(s).flatMap(p => (typeof p === 'string' ? [] : p.children)).filter(n => typeof n !== 'string' && n.tag === 'a').map(n => (n as Node).href)
  assert.deepEqual(links('see [docs](https://a.com/x) or https://b.com/y.'), ['https://a.com/x', 'https://b.com/y'])
  assert.deepEqual(links('[x](javascript:alert(1)) [y](file:///etc/passwd)'), [])
  // The real address stays visible when the text hides it.
  assert.equal(flat(format('[docs](https://a.com/x)')[0]!), 'docs (https://a.com/x)')
})

test('long replies format quickly', () => {
  const start = performance.now()
  format('*'.repeat(20_000)); format('`'.repeat(20_001)); format('[a]('.repeat(5000)); format('word **bold** `code`\n'.repeat(3000))
  assert.ok(performance.now() - start < 300, String(performance.now() - start))
})
