import { test, before, after } from 'node:test'
import assert from 'node:assert/strict'
import { mkdirSync, rmSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { execFileSync } from 'node:child_process'
import { setTimeout as sleep } from 'node:timers/promises'
import { ROOT, startEngine, type Engine } from '../src/engine.ts'
import { Api } from '../src/api.ts'
import { loadModel, memory, unloadModel } from '../src/model.ts'
import { autoAllow } from '../src/policy.ts'
import { runTurn } from '../src/turn.ts'

const MODEL = process.env.MODEL ?? 'muse-glimmer-1.5-30b-uncensored'
const dir = join(ROOT, 'work/turn')
let engine: Engine, api: Api
const session = () => api.createSession({ directory: dir, model: MODEL, level: 'low' })
const reject = () => 'reject' as const

before(async () => {
  rmSync(dir, { recursive: true, force: true })
  mkdirSync(dir, { recursive: true })
  execFileSync('git', ['init', '-q'], { cwd: dir })
  writeFileSync(join(dir, 'color.txt'), 'teal\n')
  await loadModel(MODEL, 65536, 3)
  engine = await startEngine()
  api = new Api(engine)
})
after(async () => {
  await engine?.stop()
  await unloadModel(MODEL)
})

test('memory reports sensible numbers', async () => {
  const m = await memory()
  assert.ok(m.freePercent > 0 && m.freePercent <= 100, JSON.stringify(m))
  assert.ok(m.swapUsedMb >= 0, JSON.stringify(m))
})

test('muse replies', async () => {
  const t = await runTurn(api, await session(), 'Reply with exactly the word ready.', reject, 180_000)
  assert.equal(t.outcome, 'done', JSON.stringify(t))
  assert.match(t.reply, /\bready\b/i)
  assert.ok(t.firstTokenSeconds! > 0)
})

test('muse uses a tool', async () => {
  const t = await runTurn(api, await session(), 'What color is in color.txt? One word.', p => (autoAllow(dir, p) ? 'once' : 'reject'), 180_000)
  assert.equal(t.outcome, 'done', JSON.stringify(t))
  assert.match(t.reply, /teal/i)
})

test('time limit stops the turn', async () => {
  const id = await session()
  const t = await runTurn(api, id, 'Count from 1 to 5000, one number per line. Start right away.', reject, 45_000)
  assert.equal(t.outcome, 'timeout')
  assert.ok(t.reply.length + t.thinking.length > 0, 'not exercised: it had not started writing')
  await sleep(3000)
  let connected = false, late = 0
  const signal = AbortSignal.timeout(6000)
  try {
    for await (const e of api.events(signal)) {
      if (e.type === 'server.connected') connected = true
      if (/^session\.(text|reasoning)\.delta$/.test(e.type) && e.data.sessionID === id) late++
    }
  } catch (e) {
    if (!signal.aborted) throw e
  }
  assert.ok(connected)
  assert.equal(late, 0)
})
