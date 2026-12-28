import type { Engine } from './engine.ts'

export type Level = 'low' | 'high'
export type Decision = 'once' | 'reject'
export type Permission = { id: string; sessionID: string; action: string; resources: string[]; metadata?: Record<string, unknown>; message?: string }
export type EngineEvent = { type: string; data: any }

export class Api {
  engine: Engine
  constructor(engine: Engine) {
    this.engine = engine
  }

  async request(method: string, path: string, body?: unknown, signal?: AbortSignal): Promise<Response> {
    const res = await fetch(this.engine.url + path, {
      method,
      signal,
      headers: {
        authorization: 'Basic ' + Buffer.from(`opencode:${this.engine.password}`).toString('base64'),
        ...(body === undefined ? {} : { 'content-type': 'application/json' }),
      },
      body: body === undefined ? undefined : JSON.stringify(body),
    })
    if (res.status >= 400) throw new Error(`${method} ${path} ${res.status}: ${await res.text()}`)
    return res
  }

  async json<T>(method: string, path: string, body?: unknown): Promise<T> {
    const value: any = await (await this.request(method, path, body)).json()
    return value.data ?? value
  }

  async createSession(o: { directory: string; model: string; level: Level }): Promise<string> {
    const s = await this.json<{ id: string }>('POST', '/api/session', {
      location: { directory: o.directory },
      model: { providerID: 'lmstudio', id: o.model, variant: o.level },
    })
    return s.id
  }

  async prompt(sessionID: string, text: string): Promise<void> {
    await this.request('POST', `/api/session/${sessionID}/prompt`, { text })
  }

  pending(sessionID: string): Promise<Permission[]> {
    return this.json('GET', `/api/session/${sessionID}/permission`)
  }

  async reply(sessionID: string, requestID: string, decision: Decision): Promise<void> {
    await this.request('POST', `/api/session/${sessionID}/permission/${requestID}/reply`, { decision })
  }

  async interrupt(sessionID: string): Promise<void> {
    await this.request('POST', `/api/session/${sessionID}/interrupt`)
  }

  async *events(signal: AbortSignal): AsyncGenerator<EngineEvent> {
    const res = await this.request('GET', '/api/event', undefined, signal)
    const decoder = new TextDecoder()
    let buffer = ''
    for await (const chunk of res.body!) {
      buffer += decoder.decode(chunk, { stream: true })
      const blocks = buffer.split(/\r?\n\r?\n/)
      buffer = blocks.pop()!
      for (const block of blocks) {
        const data = block.split(/\r?\n/).filter(l => l.startsWith('data:')).map(l => l.slice(5).trimStart()).join('\n')
        if (data) yield JSON.parse(data)
      }
    }
  }
}
