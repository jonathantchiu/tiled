import test from 'node:test'
import assert from 'node:assert/strict'
import { bytes, rows } from '../src/files.ts'
import { changed, empty, reduce, reopened } from '../src/state.ts'
import { find, query, size, typed } from '../src/slash.ts'
import { ink, mix, PALETTES, repaint } from '../src/theme.ts'

const skills = [['aws-iam', 'permissions'], ['humanizer', 'natural text'], ['iam-helper', 'x'], ['tdd', 'tests first, then text']].map(([name, about]) => ({ name: name!, about: about!, tokens: 100 }))
const names = (q: string) => find(skills, q).map(s => s.name)

test('a slash at the start asks for skills', () => {
  assert.equal(query('/'), '')
  assert.equal(query('/hum'), 'hum')
  for (const no of ['', 'a /x', '/a b', ' /x', '/a\n']) assert.equal(query(no), null)
})

test('skills are found by name first, then by what they do', () => {
  assert.deepEqual(names(''), ['aws-iam', 'humanizer', 'iam-helper', 'tdd'])
  assert.deepEqual(names('IAM'), ['iam-helper', 'aws-iam'])
  assert.deepEqual(names('text'), ['humanizer', 'tdd'])
  assert.deepEqual(names('zzz'), [])
})

test('a full name and a space choose the skill', () => {
  assert.deepEqual(typed(skills, '/TDD fix this\nnow'), { name: 'tdd', rest: 'fix this\nnow' })
  assert.equal(typed(skills, '/tdd'), null)
  assert.equal(typed(skills, '/usr/bin is a folder'), null)
  assert.deepEqual([size(300), size(5400)], ['short', '5k tokens'])
})

test('the skill stays with the message', () => {
  const sent = reduce(empty('/x'), { type: 'sent', text: 'go', skill: 'tdd' }, 0)
  assert.deepEqual(sent.entries[0], { kind: 'you', text: 'go', skill: 'tdd' })
  const old = reopened({ dir: null, model: 'm', level: 'low', title: 't', past: [{ type: 'you', text: 'go', skill: 'tdd' }], context: null, limit: 1, blocked: null })
  assert.deepEqual(old.entries[0], { kind: 'you', text: 'go', skill: 'tdd' })
})

test('changed files are marked until they are undone', () => {
  const changes = [{ path: 'a', kind: 'added' as const, later: false }]
  const s = reduce(empty('/x'), { type: 'undoReady', changes }, 0)
  assert.deepEqual(changed(s), changes)
  assert.deepEqual(changed(empty('/x')), [])
})

test('the file tree shows what is open, and says what is missing', () => {
  const known = new Map<string, { items: { name: string; folder: boolean }[]; more: number } | string>([
    ['', { items: [{ name: 'src', folder: true }, { name: 'bad', folder: true }, { name: 'a.txt', folder: false }], more: 3 }],
    ['src', { items: [], more: 0 }], ['bad', 'not allowed'],
  ])
  const show = (open: string[]) => rows(known, new Set(open)).map(r => '  '.repeat(r.depth) + r.name + (r.open ? ' v' : ''))
  assert.deepEqual(show([]), ['src', 'bad', 'a.txt', 'and 3 more'])
  assert.deepEqual(show(['src', 'bad', 'gone']), ['src v', '  empty', 'bad v', '  not allowed', 'a.txt', 'and 3 more'])
  assert.deepEqual([bytes(12), bytes(4200), bytes(2_500_000)], ['12 bytes', '4 KB', '2.5 MB'])
})

test('a new pane color keeps the text readable', () => {
  const dark = { gap: 9, corner: 22, ...PALETTES[0] }
  assert.equal(repaint(dark, 'pane', '#101010').text, dark.text)
  const light = repaint(dark, 'pane', '#ffffff')
  assert.equal(ink(light.text), '#ffffff')
  assert.equal(repaint(light, 'pane', '#101010').name, 'Custom')
  assert.equal(ink(repaint(light, 'pane', '#101010').text), '#14191b')
  assert.equal(repaint(dark, 'hot', '#ff0000').text, dark.text)
  assert.equal(mix('#000000', '#ffffff', 0.5), '#808080')
})
