import { execFileSync } from 'node:child_process'
import { mkdirSync, rmSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { parseArgs } from 'node:util'
import { Api, type Level } from './api.ts'
import { ROOT, startEngine } from './engine.ts'
import { loadModel, memory, unloadModel } from './model.ts'
import { autoAllow } from './policy.ts'
import { tasks } from './tasks.ts'
import { runTurn } from './turn.ts'

const { values } = parseArgs({
  options: { model: { type: 'string' }, level: { type: 'string', default: 'high' }, context: { type: 'string', default: '65536' }, only: { type: 'string' }, app: { type: 'boolean', default: false } },
})
const model = values.model!, level = values.level as Level, context = Number(values.context)
const name = `${values.app ? 'app-' : ''}${model.replaceAll('/', '_')}-${level}`
const work = join(ROOT, 'work/jobs', name)
rmSync(work, { recursive: true, force: true })
mkdirSync(join(work, 'transcripts'), { recursive: true })
mkdirSync(join(ROOT, 'results'), { recursive: true })

const results: any[] = []
let engine
try {
  await loadModel(model, context, 3)
  engine = values.app ? undefined : await startEngine()
  const api = engine && new Api(engine)
  for (const task of tasks.filter(t => !values.only || values.only.split(',').includes(t.id))) {
    const dir = join(work, `Mes Fichiers été ${task.id}`)
    mkdirSync(dir)
    execFileSync('git', ['init', '-q'], { cwd: dir })
    await task.setup(dir)
    const before = await memory()
    if (!api) {
      // Through the app's own code: approvals, undo copies and all.
      const args = [join(work, 'data'), dir, model, level, task.prompt]
      const turn = JSON.parse(execFileSync(join(ROOT, '../app/src-tauri/target/debug/examples/job'), args, { encoding: 'utf8', maxBuffer: 1e8 }))
      const reason = turn.outcome === 'done' ? await task.check(dir, turn.reply ?? '') : `${turn.outcome} ${turn.error ?? ''}`.trim()
      results.push({ task: task.id, pass: reason === null, reason, steps: turn.steps, tokensPerSecond: +turn.tokensPerSecond.toFixed(1), before, after: await memory(), turn })
      console.log(`${reason === null ? 'PASS' : 'FAIL'} ${task.id.padEnd(7)} ${turn.seconds.toFixed(0).padStart(4)}s  ${turn.steps} steps  ${turn.changes.length} changed  ${reason ?? ''}`)
      continue
    }
    const id = await api.createSession({ directory: dir, model, level })
    const turn = await runTurn(api, id, task.prompt, p => (p.action === 'edit' || p.action === 'shell' || autoAllow(dir, p) ? 'once' : 'reject'), 600_000)
    const messages = await api.json<any[]>('GET', `/api/session/${id}/message?limit=200`)
    writeFileSync(join(work, 'transcripts', task.id + '.json'), JSON.stringify(messages, null, 1))

    const replies = messages.filter(m => m.type === 'assistant' && m.tokens && m.time.streamed && m.time.firstToken)
    const tokens = replies.reduce((n, m) => n + m.tokens.output + m.tokens.reasoning, 0)
    const writing = replies.reduce((n, m) => n + m.time.streamed - m.time.firstToken, 0) / 1000
    const reason = turn.outcome === 'done' ? await task.check(dir, turn.reply) : `${turn.outcome} ${turn.error ?? ''}`.trim()
    results.push({ task: task.id, pass: reason === null, reason, steps: replies.length, tokens, tokensPerSecond: writing ? +(tokens / writing).toFixed(1) : null, before, after: await memory(), turn })
    console.log(`${reason === null ? 'PASS' : 'FAIL'} ${task.id.padEnd(7)} ${turn.seconds.toFixed(0).padStart(4)}s  ${replies.length} steps  ${tokens} tokens  ${reason ?? ''}`)
  }
} finally {
  await engine?.stop()
  await unloadModel(model)
}
const score = `${results.filter(r => r.pass).length}/${results.length}`
if (!values.only) writeFileSync(join(ROOT, 'results', name + '.json'), JSON.stringify({ model, level, context, score, results }, null, 2) + '\n')
console.log(score)
