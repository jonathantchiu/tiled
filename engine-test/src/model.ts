import { execFile } from 'node:child_process'
import { homedir } from 'node:os'
import { join } from 'node:path'
import { promisify } from 'node:util'

const run = promisify(execFile)
const lms = (...args: string[]) => run(join(homedir(), '.lmstudio/bin/lms'), args, { timeout: 300_000 })
let startedServer = false

export async function loadModel(id: string, context: number, parallel: number): Promise<void> {
  const up = await fetch('http://127.0.0.1:1234/v1/models').then(r => r.ok, () => false)
  if (!up) {
    await lms('server', 'start', '--port', '1234')
    startedServer = true
  }
  await lms('load', id, '-c', String(context), '--parallel', String(parallel), '--ttl', '600', '-y')
}

/** Unloads the model, and stops the LM Studio server if loadModel started it. */
export async function unloadModel(id: string): Promise<void> {
  await lms('unload', id).catch(e => { if (!/not found|no model|cannot find/i.test(String(e.stderr ?? e))) throw e })
  if (startedServer) await lms('server', 'stop')
  startedServer = false
}

export async function memory(): Promise<{ freePercent: number; swapUsedMb: number }> {
  const [pressure, swap] = await Promise.all([run('/usr/bin/memory_pressure'), run('/usr/sbin/sysctl', ['-n', 'vm.swapusage'])])
  return {
    freePercent: Number(pressure.stdout.match(/free percentage: (\d+)%/)![1]),
    swapUsedMb: Number(swap.stdout.match(/used = ([\d.]+)M/)![1]),
  }
}
