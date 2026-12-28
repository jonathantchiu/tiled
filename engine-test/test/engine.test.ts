import { test, after } from 'node:test'
import assert from 'node:assert/strict'
import { existsSync, statSync } from 'node:fs'
import { homedir } from 'node:os'
import { join } from 'node:path'
import { once } from 'node:events'
import { ROOT, OPENCODE, sandboxed, startEngine } from '../src/engine.ts'

const auth = (password: string) => ({ authorization: 'Basic ' + Buffer.from(`opencode:${password}`).toString('base64') })

async function run(command: string[]) {
  const child = sandboxed(command)
  let output = ''
  child.stdout!.on('data', d => (output += d))
  child.stderr!.on('data', d => (output += d))
  const [code] = await once(child, 'close')
  return { code, output }
}

const oldData = join(homedir(), '.local/share/opencode/opencode-local.db')
const stamp = () => existsSync(oldData) ? [statSync(oldData).size, statSync(oldData).mtimeMs] : null

const before = stamp()
let engine: Awaited<ReturnType<typeof startEngine>> | undefined
after(() => engine?.stop())

test('sandbox blocks writes outside the test folder', async () => {
  const target = '/private/tmp/engine-test-escape'
  const { code } = await run(['/usr/bin/touch', target])
  assert.notEqual(code, 0)
  assert.equal(existsSync(target), false)
})

test('sandbox blocks the internet', async () => {
  const { code } = await run(['/usr/bin/curl', '-sS', '-m', '5', 'https://example.com'])
  assert.notEqual(code, 0)
})

test('engine needs its password', async () => {
  engine = await startEngine()
  assert.equal((await fetch(engine.url + '/api/info')).status, 401)
  assert.equal((await fetch(engine.url + '/api/info', { headers: auth(engine.password) })).status, 200)
})

test('engine reports the pinned version', async () => {
  const info: any = await (await fetch(engine!.url + '/api/info', { headers: auth(engine!.password) })).json()
  assert.equal((info.data ?? info).version, '2.6.7')
})

test('engine uses only private folders', async () => {
  const { code, output } = await run([OPENCODE, 'debug', 'paths'])
  assert.equal(code, 0, output)
  const paths = output.match(/\/\S+/g) ?? []
  assert.ok(paths.length >= 5, output)
  for (const p of paths) assert.ok(p.startsWith(ROOT), p)
})

test('stop leaves nothing running', async () => {
  const { url } = engine!
  await engine!.stop()
  await assert.rejects(fetch(url + '/api/info'))
})

test('existing data is untouched', () => {
  assert.deepEqual(stamp(), before)
})
