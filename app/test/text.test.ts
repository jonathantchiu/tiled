import test from 'node:test'
import assert from 'node:assert/strict'
import { clock, patchLines, tidyFolder, tooWide, visible } from '../src/text.ts'

test('hidden characters in a command are shown', () => {
  assert.equal(visible('ls\u202e gnp\u200b\u0007 é 日本\t\n'), 'ls⟨U+202E⟩ gnp⟨U+200B⟩⟨U+0007⟩ é 日本\t\n')
  assert.equal(visible('rm a\r\nls\rx'), 'rm a⟨U+000D⟩\nls⟨U+000D⟩x')
})

test('the home folder and anything above it is too wide', () => {
  const wide = (p: string) => tooWide(p, '/Users/me')
  for (const p of ['~', '~/', '/Users/me', '/Users/me/', '/users/ME', '/Users', '/', '~/x/..', '/Users/me/./']) assert.equal(wide(p), true, p)
  for (const p of ['~/code', '/Users/me/code', '/Users/mel', '/tmp', '']) assert.equal(wide(p), false, p)
})

test('typed folders become full paths', () => {
  assert.equal(tidyFolder(' ~/code/ ', '/Users/me'), '/Users/me/code')
  assert.equal(tidyFolder('code/x', '/Users/me'), '/Users/me/code/x')
  assert.equal(tidyFolder('/tmp/a/../b', '/Users/me'), '/tmp/b')
  assert.equal(tidyFolder('/', '/Users/me'), '/')
})

test('a change is shown line by line without its header', () => {
  const patch = 'Index: a.txt\n===================================================================\n--- a.txt\n+++ a.txt\n@@ -1,2 +1,2 @@\n-red\n+blue\n --- keep\n\\ No newline at end of file\n'
  assert.deepEqual(patchLines(patch), [
    { kind: 'place', text: '@@ -1,2 +1,2 @@' }, { kind: 'old', text: '-red' }, { kind: 'new', text: '+blue' }, { kind: 'same', text: ' --- keep' },
  ])
  // A removed line that looks like a header is still shown.
  assert.deepEqual(patchLines('--- a\n+++ a\n@@ -1 +0,0 @@\n--- old title\n').at(-1), { kind: 'old', text: '--- old title' })
})

test('durations are short', () => {
  assert.deepEqual([0, 12, 60, 125, 3725].map(clock), ['0s', '12s', '1m 00s', '2m 05s', '62m 05s'])
})
