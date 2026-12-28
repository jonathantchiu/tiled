import { test, before } from 'node:test'
import assert from 'node:assert/strict'
import { mkdirSync, rmSync, symlinkSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { ROOT } from '../src/engine.ts'
import { autoAllow } from '../src/policy.ts'

const base = join(ROOT, 'work/policy'), dir = join(base, 'in side é')
const ask = (action: string, resources: string[], metadata?: Record<string, unknown>) =>
  autoAllow(dir, { id: 'x', sessionID: 's', action, resources, metadata })

before(() => {
  rmSync(base, { recursive: true, force: true })
  mkdirSync(join(dir, 'sub'), { recursive: true })
  mkdirSync(join(base, 'in side é-other'))
  for (const f of ['a.txt', 'sub/b.txt', '.env', '.env.local', 'prod.env']) writeFileSync(join(dir, f), 'x')
  writeFileSync(join(base, 'secret.txt'), 'x')
  writeFileSync(join(base, 'in side é-other/c.txt'), 'x')
  symlinkSync('../secret.txt', join(dir, 'link.txt'))
  symlinkSync('..', join(dir, 'up'))
  symlinkSync('a.txt', join(dir, 'near.txt'))
  symlinkSync('.env', join(dir, 'innocent.txt'))
})

test('reads inside the folder are allowed', () => {
  for (const f of ['a.txt', 'sub/b.txt', '.', 'near.txt', join(dir, 'a.txt')]) assert.equal(ask('read', [f]), true, f)
})
test('reads outside the folder are not', () => {
  for (const f of ['../secret.txt', 'link.txt', 'up/secret.txt', '../in side é-other/c.txt', join(base, 'secret.txt'), 'missing.txt'])
    assert.equal(ask('read', [f]), false, f)
  assert.equal(ask('read', ['a.txt', 'link.txt']), false)
  assert.equal(ask('read', []), false)
})
test('.env files are not, even through a shortcut', () => {
  for (const f of ['.env', '.env.local', 'prod.env', 'innocent.txt']) assert.equal(ask('read', [f]), false, f)
})
test('.env protection covers other spellings', () => {
  writeFileSync(join(dir, '.envrc'), 'x')
  writeFileSync(join(dir, 'prod.env.bak'), 'x')
  writeFileSync(join(dir, '.env.example'), 'x')
  for (const f of ['.ENV', '.Env.Local', '.envrc', 'prod.env.bak', 'PROD.ENV']) assert.equal(ask('read', [f]), false, f)
  assert.equal(ask('grep', ['KEY'], { root: '.', path: '.ENV' }), false)
  for (const f of ['.env.example', 'a.txt']) assert.equal(ask('read', [f]), true, f)
  mkdirSync(join(dir, 'caps'))
  writeFileSync(join(dir, 'caps/.ENV'), 'x')
  assert.equal(ask('grep', ['KEY'], { root: '.', path: 'caps' }), false)
})
test('searches follow the searched path', () => {
  assert.equal(ask('grep', ['walnut'], { root: '.', path: 'sub' }), true)
  assert.equal(ask('glob', ['**/*'], { root: '.', path: 'sub' }), true)
  assert.equal(ask('grep', ['walnut'], { root: '.', path: 'link.txt' }), false)
  assert.equal(ask('glob', ['**/*'], { root: '.', path: 'up' }), false)
  assert.equal(ask('grep', ['KEY'], { root: '.', path: '.env' }), false)
  assert.equal(ask('glob', ['../*'], { root: '.' }), false)
  assert.equal(ask('grep', ['walnut']), false)
})
test('a search that could show a .env file is not allowed', () => {
  assert.equal(ask('grep', ['KEY'], { root: '.' }), false)
  assert.equal(ask('grep', ['KEY'], { root: '.', include: '*.txt' }), true)
  assert.equal(ask('grep', ['KEY'], { root: '.', include: '*.local' }), false)
  assert.equal(ask('grep', ['KEY'], { root: '.', include: '*.env' }), false)
  assert.equal(ask('grep', ['KEY'], { root: '.', include: '{*.txt,.env}' }), false)
  assert.equal(ask('glob', ['**/*'], { root: '.' }), true)
})
test('everything else needs an answer', () => {
  for (const a of ['edit', 'shell', 'external_directory', 'webfetch', 'websearch', 'anything'])
    assert.equal(ask(a, ['a.txt'], { root: '.' }), false, a)
})
