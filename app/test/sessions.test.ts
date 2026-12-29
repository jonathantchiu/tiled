import test from 'node:test'
import assert from 'node:assert/strict'
import { dot, folders, strongest, titleOf } from '../src/sessions.ts'
import { empty, fromPast, reduce, reopened } from '../src/state.ts'
import type { Ask, Opened, Past, Session } from '../src/types.ts'

const session = (id: string, dir: string | null, used: number): Session => ({ id, title: id, dir, used })

test('folders and their sessions: what was used last comes first', () => {
  const list = folders([session('a', '/me/site', 1), session('b', '/me/notes', 5), session('c', null, 3), session('d', '/me/site', 9), session('e', '/me/notes', 6)])
  assert.deepEqual(list.map(f => [f.name, f.sessions.map(s => s.id)]), [['site', ['d', 'a']], ['notes', ['e', 'b']], ['just chat', ['c']]])
  assert.deepEqual(folders([]), [])
})

test('folders with the same name can be told apart', () => {
  const names = (...dirs: string[]) => folders(dirs.map((d, i) => session(d, d, -i))).map(f => f.name)
  assert.deepEqual(names('/me/code/site', '/me/old/site', '/me/notes'), ['code/site', 'old/site', 'notes'])
  assert.deepEqual(names('/a/x/site', '/b/x/site'), ['a/x/site', 'b/x/site'])
  assert.deepEqual(names('/site', '/me/site', '/'), ['site', 'me/site', '/'])
})

const ask: Ask = { id: 'p', kind: 'edit', title: '', detail: [], patch: null, files: [], canAllowEdits: false, canChange: true, warning: null }
test('a dot tells whether a chat works or waits', () => {
  const idle = empty()
  const busy = reduce(idle, { type: 'sent', text: 'hi' }, 1)
  const waiting = reduce(busy, { type: 'ask', ask }, 2)
  assert.deepEqual([idle, busy, waiting].map(dot), [null, 'busy', 'ask'])
  assert.equal(dot(reduce(waiting, { type: 'answered', id: 'p', allowed: true }, 3)), 'busy')
  assert.equal(dot(reduce(waiting, { type: 'ended', outcome: 'stopped', error: null }, 3)), null)
  assert.deepEqual([strongest([null, 'busy', 'ask']), strongest(['busy', null]), strongest([])], ['ask', 'busy', null])
})

test('a reopened chat shows what a live one would', () => {
  const past: Past[] = [
    { type: 'you', text: 'hi' }, { type: 'thinking', text: 'hm', seconds: 4 },
    { type: 'tool', id: 't', name: 'read', input: { path: '/me/site/a.txt' }, ok: true, output: 'red' },
    { type: 'text', message: 'm', text: 'It is red.' }, { type: 'undo', changes: [], undone: true },
    { type: 'shortened' }, { type: 'stopped' }, { type: 'denied' }, { type: 'failed', error: 'no memory' }, { type: 'cutOff' },
  ]
  const entries = fromPast(past, '/me/site')
  assert.deepEqual(entries.map(e => e.kind), ['you', 'thinking', 'tool', 'text', 'undo', 'note', 'note', 'note', 'note', 'note'])
  assert.deepEqual(entries[2], { kind: 'tool', id: 't', label: 'read a.txt', output: 'red', ok: true })
  assert.deepEqual(entries.flatMap(e => (e.kind === 'note' ? [e.bad] : [])), [false, false, false, true, true])
  const live = (['stopped', 'denied'] as const).map(outcome => reduce(empty(), { type: 'ended', outcome, error: null }, 1).entries[0])
  assert.deepEqual(entries.slice(6, 8), live)
  const opened: Opened = { dir: '/me/site', model: 'm', level: 'low', title: 't', past, context: 100, limit: 1000, blocked: null }
  const state = reopened(opened)
  assert.deepEqual([state.busy, state.context, state.dir], [null, { used: 100, limit: 1000 }, '/me/site'])
  assert.equal(reopened({ ...opened, context: null }).context, null)
})

test('a session is named after its first message', () => {
  assert.equal(titleOf('  Fix the\n login bug?! '), 'Fix the login bug')
  assert.equal(titleOf('a b c d e f g h i j k l m n'), 'a b c d e f g h i j k l')
  assert.equal(titleOf('x'.repeat(5000)).length, 120)
  assert.equal(titleOf(' ??? '), '???')
  const cut = titleOf('x'.repeat(119) + '😀😀')
  assert.equal(cut, 'x'.repeat(119) + '😀', 'never half a character')
})

test('a chat that got a new folder can no longer undo in the old one', () => {
  const undo: Past = { type: 'undo', changes: [], undone: false }
  const s = reduce(reopened({ dir: '/old', model: 'm', level: 'low', title: 't', past: [undo], context: null, limit: 1, blocked: 'missing' }), { type: 'relocated', dir: '/new' }, 1)
  assert.equal(s.dir, '/new')
  assert.ok(s.entries[0]!.kind === 'undo' && s.entries[0]!.stage === 'old')
})

test('the home folder is called the whole Mac', () => {
  const at = (dir: string) => ({ id: dir, title: dir, dir, used: 1 })
  assert.deepEqual(folders([at('/Users/me'), at('/Users/me/code')], '/Users/me').map(f => f.name), ['whole Mac', 'code'])
})
