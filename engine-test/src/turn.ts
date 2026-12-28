import { setTimeout as sleep } from 'node:timers/promises'
import type { Api, Decision, Permission } from './api.ts'

export type Turn = {
  outcome: 'done' | 'failed' | 'timeout'
  reply: string
  thinking: string
  approvals: { action: string; resources: string[]; decision: Decision }[]
  seconds: number
  firstTokenSeconds: number | null
  error?: string
}

export async function runTurn(api: Api, sessionID: string, text: string, decide: (p: Permission) => Decision, timeoutMs: number): Promise<Turn> {
  const started = Date.now()
  const elapsed = () => (Date.now() - started) / 1000
  const turn: Turn = { outcome: 'timeout', reply: '', thinking: '', approvals: [], seconds: 0, firstTokenSeconds: null }
  const stop = new AbortController()
  const answered = new Set<string>()
  let replying: string | undefined

  const answer = async (p: Permission) => {
    if (answered.has(p.id)) return
    answered.add(p.id)
    const decision = decide(p)
    turn.approvals.push({ action: p.action, resources: p.resources, decision })
    await api.reply(sessionID, p.id, decision)
  }

  let ready!: () => void
  const connected = new Promise<void>(resolve => (ready = resolve))

  const listen = async () => {
    for await (const { type, data } of api.events(stop.signal)) {
      if (type === 'server.connected') ready()
      if (data?.sessionID !== sessionID) continue
      if (type === 'session.text.delta' || type === 'session.reasoning.delta') {
        turn.firstTokenSeconds ??= elapsed()
        if (type === 'session.reasoning.delta') turn.thinking += data.delta
        else {
          if (data.assistantMessageID !== replying) turn.reply = '' // a new message replaces notes written between steps
          replying = data.assistantMessageID
          turn.reply += data.delta
        }
      } else if (type === 'permission.asked') await answer(data)
      else if (type === 'session.execution.succeeded') return void (turn.outcome = 'done')
      else if (type === 'session.execution.failed' || type === 'session.execution.interrupted') {
        turn.outcome = 'failed'
        turn.error = data.error?.message ?? 'interrupted' // refusing a request also interrupts the turn
        return
      }
    }
    throw new Error('event stream closed before the turn finished')
  }

  // Events are not resent if missed, so waiting requests are also looked up directly.
  const poll = async () => {
    while (!stop.signal.aborted) {
      for (const p of await api.pending(sessionID)) await answer(p)
      await sleep(1000, undefined, { signal: stop.signal })
    }
  }

  const listening = listen()
  try {
    await Promise.race([connected, listening])
    await api.prompt(sessionID, text)
    await Promise.race([listening, poll(), sleep(timeoutMs, undefined, { signal: stop.signal })])
  } finally {
    stop.abort()
    listening.catch(() => {})
  }
  if (turn.outcome === 'timeout') await api.interrupt(sessionID)
  turn.seconds = elapsed()
  return turn
}
