import { execFileSync } from 'node:child_process'
import { cpSync, mkdirSync, rmSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { parseArgs } from 'node:util'
import { setTimeout as sleep } from 'node:timers/promises'
import { Api, type Level } from './api.ts'
import { ROOT, startEngine } from './engine.ts'
import { loadModel, memory, unloadModel } from './model.ts'
import { autoAllow } from './policy.ts'
import { tasks } from './tasks.ts'
import { runTurn } from './turn.ts'

const { values } = parseArgs({
  options: { model: { type: 'string' }, context: { type: 'string', default: '65536' }, long: { type: 'string', default: '36000' }, only: { type: 'string' } },
})
const model = values.model!, context = Number(values.context), longTokens = Number(values.long)
const name = `checks-${model.replaceAll('/', '_')}`
const work = join(ROOT, 'work', name)
const skills = join(ROOT, 'home/.agents/skills')
const wanted = (id: string) => !values.only || values.only.split(',').includes(id)
rmSync(work, { recursive: true, force: true })

const folder = (id: string) => {
  const dir = join(work, id)
  mkdirSync(dir, { recursive: true })
  execFileSync('git', ['init', '-q'], { cwd: dir })
  return dir
}
// 17 tokens per line was measured with Muse; actual counts are recorded with each result.
const filler = (tokens: number, seed: number) =>
  Array.from({ length: Math.round(tokens / 17) }, (_, i) => `Entry ${i + 1}: shelf ${(i * 7 + seed) % 89} holds ${(i * 31 + seed) % 977} jars.`).join('\n')
const median = (list: number[]) => [...list].sort((a, b) => a - b)[Math.floor(list.length / 2)]

const out: Record<string, any> = { model, context }
let engine: Awaited<ReturnType<typeof startEngine>> | undefined
try {
  rmSync(skills, { recursive: true, force: true })
  cpSync(join(ROOT, 'fixtures/skills'), skills, { recursive: true })
  await loadModel(model, context, 3)
  engine = await startEngine()
  const api = new Api(engine)
  const reject = () => 'reject' as const
  const start = (dir: string, level: Level) => api.createSession({ directory: dir, model, level })

  /** Token counts and speed for a session, from what the engine recorded. */
  const stats = async (id: string) => {
    const messages = await api.json<any[]>('GET', `/api/session/${id}/message?limit=200`)
    const replies = messages.filter(m => m.type === 'assistant' && m.tokens && m.time.streamed && m.time.firstToken)
    const written = replies.reduce((n, m) => n + m.tokens.output + m.tokens.reasoning, 0)
    const seconds = replies.reduce((n, m) => n + m.time.streamed - m.time.firstToken, 0) / 1000
    return {
      inputTokens: Math.max(0, ...replies.map(m => m.tokens.input + (m.tokens.cache?.read ?? 0) + (m.tokens.cache?.write ?? 0))),
      tokensPerSecond: seconds ? +(written / seconds).toFixed(1) : null,
      shortened: messages.some(m => /compact/i.test(m.type)),
    }
  }
  const recall = async (id: string, word: string, tokens: number, seed: number) => {
    const turn = await runTurn(api, id, `The code word is ${word}.\n\n${filler(tokens, seed)}\n\nWhat is the code word given at the start of this message? Reply with only the word. Then, on new lines, count from 1 to 40.`, reject, 900_000)
    return { word, reply: turn.reply.slice(0, 60), ok: turn.outcome === 'done' && turn.reply.toLowerCase().includes(word), outcome: turn.outcome, error: turn.error, seconds: turn.seconds, firstTokenSeconds: turn.firstTokenSeconds, ...(await stats(id)) }
  }

  if (wanted('memory')) {
    const samples = [await memory()]
    let busy = true
    const watch = (async () => { while (busy) { samples.push(await memory()); await sleep(5000) } })()
    const result = await recall(await start(folder('memory'), 'low'), 'marigold', longTokens, 3)
    busy = false
    await watch
    const lowestFreePercent = Math.min(...samples.map(s => s.freePercent)), highestSwapMb = Math.max(...samples.map(s => s.swapUsedMb))
    out.memory = { pass: result.ok && lowestFreePercent >= 10, lowestFreePercent, highestSwapMb, ...result }
    console.log('memory', JSON.stringify(out.memory))
  }

  if (wanted('sharing')) {
    const words = ['juniper', 'cobalt', 'saffron']
    const chats = await Promise.all(words.map(async (w, i) => recall(await start(folder('share-' + w), 'low'), w, 15_000, 11 * (i + 1))))
    const mixed = chats.some((c, i) => words.some((w, j) => j !== i && c.reply.toLowerCase().includes(w)))
    out.sharing = { pass: chats.every(c => c.ok) && !mixed, mixed, chats }
    console.log('sharing', JSON.stringify(out.sharing))
  }

  if (wanted('thinking')) {
    const lengths: Record<Level, number[]> = { low: [], high: [] }
    for (const level of ['low', 'high'] as const)
      for (const t of tasks.filter(t => ['count', 'edit', 'sum'].includes(t.id))) {
        const dir = folder(`think-${level}-${t.id}`)
        await t.setup(dir)
        const turn = await runTurn(api, await start(dir, level), t.prompt, p => (p.action === 'edit' || p.action === 'shell' || autoAllow(dir, p) ? 'once' : 'reject'), 600_000)
        lengths[level].push(turn.thinking.length)
      }
    out.thinking = { pass: median(lengths.high) >= 1.5 * median(lengths.low), ...lengths }
    console.log('thinking', JSON.stringify(out.thinking))
  }

  if (wanted('skills')) {
    const dir = folder('skills')
    const list = 'List the exact names of all skills available to you, one per line. Do not load any.'
    const allowSkill = (p: { action: string }) => (p.action === 'skill' ? 'once' as const : 'reject' as const)
    const listed = await runTurn(api, await start(dir, 'low'), list, reject, 300_000)

    const byName = async (skill: string, denied: boolean) => {
      const id = await start(dir, 'low')
      if (denied) await api.request('PATCH', `/api/session/${id}`, { permissions: [{ action: 'skill', resource: skill, effect: 'deny' }] })
      const visible = denied ? (await runTurn(api, id, list, reject, 300_000)).reply.includes(skill) : undefined
      try {
        await api.request('POST', `/api/experimental/session/${id}/skill`, { id: skill, resume: false })
      } catch (e) {
        return { visible, started: false, error: String(e).slice(0, 200) }
      }
      const turn = await runTurn(api, id, 'Greet me in one short sentence.', allowSkill, 300_000)
      return { visible, started: /PLAIN-7|HIDDEN-9/.test(turn.reply), reply: turn.reply.slice(0, 120) }
    }
    const hidden = await byName('greet-hidden', false)
    out.skills = {
      pass: listed.reply.includes('greet-plain') && !listed.reply.includes('greet-hidden') && hidden.started,
      listed: listed.reply.slice(0, 200), hiddenByHeader: hidden, hiddenByRule: await byName('greet-plain', true),
    }
    console.log('skills', JSON.stringify(out.skills))
  }
} finally {
  await engine?.stop()
  rmSync(skills, { recursive: true, force: true })
  await unloadModel(model)
}
writeFileSync(join(ROOT, 'results', `${name}${values.only ? '-' + values.only.replaceAll(',', '-') : ''}.json`), JSON.stringify(out, null, 2) + '\n')
for (const k of ['memory', 'sharing', 'thinking', 'skills']) if (out[k]) console.log(k.padEnd(9), out[k].pass ? 'PASS' : 'FAIL')
