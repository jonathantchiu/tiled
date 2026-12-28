import { test } from 'node:test'
import assert from 'node:assert/strict'
import type { Api } from '../src/api.ts'
import { runTurn } from '../src/turn.ts'

test('reply is only the last message, not the notes before it', async () => {
  const text = (assistantMessageID: string, delta: string) => ({ type: 'session.text.delta', data: { sessionID: 's', assistantMessageID, delta } })
  const api = {
    async *events() {
      yield { type: 'server.connected', data: {} }
      yield text('m1', 'Found 7, checking.')
      yield text('m2', '7')
      yield text('m2', ' files')
      yield { type: 'session.execution.succeeded', data: { sessionID: 's' } }
    },
    prompt: async () => {}, pending: async () => [], reply: async () => {}, interrupt: async () => {},
  } as unknown as Api
  const turn = await runTurn(api, 's', 'x', () => 'reject', 5000)
  assert.equal(turn.reply, '7 files')
})

test('a turn the engine interrupts ends right away', async () => {
  const api = {
    async *events(signal: AbortSignal) {
      yield { type: 'server.connected', data: {} }
      yield { type: 'session.execution.interrupted', data: { sessionID: 's' } }
      await new Promise(resolve => signal.addEventListener('abort', resolve))
    },
    prompt: async () => {}, pending: async () => [], reply: async () => {}, interrupt: async () => {},
  } as unknown as Api
  const turn = await runTurn(api, 's', 'x', () => 'reject', 1500)
  assert.equal(turn.outcome, 'failed')
  assert.equal(turn.error, 'interrupted')
})
