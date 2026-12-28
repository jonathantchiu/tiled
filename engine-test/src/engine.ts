import { spawn, type ChildProcess } from 'node:child_process'
import { randomBytes } from 'node:crypto'
import { copyFileSync, mkdirSync } from 'node:fs'
import { homedir } from 'node:os'
import { dirname, join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'

export type Engine = { url: string; password: string; stop(): Promise<void> }

export const ROOT = dirname(import.meta.dirname)
export const OPENCODE = join(ROOT, 'node_modules/.bin/opencode')
const HOME = join(ROOT, 'home')

/** Runs a command that can only write inside ROOT, cannot read the home folder, and has no internet. */
export function sandboxed(command: string[], env: Record<string, string> = {}): ChildProcess {
  for (const d of ['tmp', 'work', 'home/.config/opencode']) mkdirSync(join(ROOT, d), { recursive: true })
  return spawn(
    '/usr/bin/sandbox-exec',
    ['-f', join(ROOT, 'engine.sb'), '-D', `ROOT=${ROOT}`, '-D', `USERHOME=${homedir()}`, ...command],
    {
      cwd: join(ROOT, 'work'),
      detached: true, // own process group, so stop() also ends anything the model started
      stdio: ['ignore', 'pipe', 'pipe'],
      env: {
        PATH: '/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin',
        LANG: 'en_US.UTF-8',
        SHELL: '/bin/zsh',
        HOME,
        TMPDIR: join(ROOT, 'tmp'),
        XDG_CONFIG_HOME: join(HOME, '.config'),
        XDG_DATA_HOME: join(HOME, '.local/share'),
        XDG_CACHE_HOME: join(HOME, '.cache'),
        XDG_STATE_HOME: join(HOME, '.local/state'),
        OPENCODE_DISABLE_FREE_MODELS: '1',
        OPENCODE_CONFIG_PROJECT_DISABLE: '1', // a project's own settings could switch approvals off
        ...env,
      },
    },
  )
}

export async function startEngine({ port = 4196 }: { port?: number } = {}): Promise<Engine> {
  const password = randomBytes(24).toString('hex')
  const url = `http://127.0.0.1:${port}`
  mkdirSync(join(HOME, '.config/opencode'), { recursive: true })
  copyFileSync(join(ROOT, 'config/opencode.json'), join(HOME, '.config/opencode/opencode.json'))

  const child = sandboxed([OPENCODE, 'serve', '--hostname', '127.0.0.1', '--port', String(port)], { OPENCODE_PASSWORD: password })
  let output = ''
  for (const s of [child.stdout!, child.stderr!]) s.on('data', d => (output = (output + d).slice(-8000)))
  const exited = new Promise<void>(resolve => child.once('exit', () => resolve()))
  const signal = (name: NodeJS.Signals) => { try { process.kill(-child.pid!, name) } catch {} }

  const stop = async () => {
    signal('SIGTERM')
    await Promise.race([exited, sleep(5000, undefined, { ref: false })])
    signal('SIGKILL')
    await exited
  }

  const headers = { authorization: 'Basic ' + Buffer.from(`opencode:${password}`).toString('base64') }
  for (const end = Date.now() + 30_000; Date.now() < end && child.exitCode === null; await sleep(200)) {
    const ok = await fetch(url + '/api/info', { headers }).then(r => r.status === 200, () => false)
    if (ok) return { url, password, stop }
  }
  await stop()
  throw new Error('OpenCode did not start:\n' + output)
}
