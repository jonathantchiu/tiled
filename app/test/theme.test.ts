import test from 'node:test'
import assert from 'node:assert/strict'
import { applyTheme, ink } from '../src/theme.ts'

test('text on a color stays readable', () => {
  assert.equal(ink('#4bf90b'), '#14191b')
  assert.equal(ink('#142333'), '#ffffff')
})

test('a theme sets every style value', () => {
  const set: Record<string, string> = {}
  applyTheme(
    { name: 'Signal', bg: '#162331', pane: '#142333', text: '#dce7f0', hot: '#4bf90b', ok: '#7fcfb6', link: '#8dbcf5', gap: 9, corner: 22 },
    { setProperty: (k: string, v: string | null) => void (set[k] = v ?? '') },
  )
  assert.deepEqual(set, {
    '--bg': '#162331', '--pane': '#142333', '--text': '#dce7f0', '--hot': '#4bf90b', '--ok': '#7fcfb6', '--link': '#8dbcf5',
    '--on-hot': '#14191b', '--on-ok': '#14191b', '--gap': '9px', '--rad': '22px',
  })
})
