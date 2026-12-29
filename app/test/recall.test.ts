import test from 'node:test'
import assert from 'node:assert/strict'
import { recall } from '../src/recall.ts'

const say = (text: string, skill: string | null = null) => ({ text, skill })

test('up goes back through sent messages, down returns to what was typed', () => {
  const r = recall(() => [say('one'), say('two', 'tidy'), say('three')])
  assert.deepEqual(r.step(say('draft', 'pdf'), -1), say('three'))
  assert.deepEqual(r.step(say('three'), -1), say('two', 'tidy'))
  assert.deepEqual(r.step(say('two', 'tidy'), -1), say('one'))
  assert.equal(r.step(say('one'), -1), null)
  assert.deepEqual(r.step(say('one'), 1), say('two', 'tidy'))
  assert.deepEqual(r.step(say('two', 'tidy'), 1), say('three'))
  assert.deepEqual(r.step(say('three'), 1), say('draft', 'pdf'))
  assert.equal(r.step(say('draft', 'pdf'), 1), null)
})

test('the same message sent twice in a row counts once', () => {
  const r = recall(() => [say('one'), say('go on'), say('go on')])
  assert.deepEqual(r.step(say(''), -1), say('go on'))
  assert.deepEqual(r.step(say('go on'), -1), say('one'))
})

test('a recalled message that was changed is a new draft', () => {
  const r = recall(() => [say('one'), say('two')])
  r.step(say(''), -1)
  assert.equal(r.showing(say('two')), true)
  assert.equal(r.showing(say('two!')), false)
  assert.equal(r.step(say('two!'), 1), null)
  assert.deepEqual(r.step(say('two!'), -1), say('two'))
  assert.deepEqual(r.step(say('two'), 1), say('two!'))
})

test('a message sent in between is the first one again', () => {
  const sent = [say('one')]
  const r = recall(() => sent)
  assert.deepEqual(r.step(say(''), -1), say('one'))
  sent.push(say('two'))
  r.reset()
  assert.deepEqual(r.step(say(''), -1), say('two'))
})

test('nothing was sent yet', () => {
  const r = recall(() => [])
  assert.equal(r.step(say('x'), -1), null)
  assert.equal(r.step(say('x'), 1), null)
})
