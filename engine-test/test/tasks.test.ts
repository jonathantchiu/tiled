import { test } from 'node:test'
import assert from 'node:assert/strict'
import { mkdirSync, rmSync } from 'node:fs'
import { join } from 'node:path'
import { ROOT } from '../src/engine.ts'
import { tasks } from '../src/tasks.ts'

const fresh = async (id: string, kind: string) => {
  const dir = join(ROOT, 'work/task-tests', `Mes Fichiers été ${id} ${kind}`)
  rmSync(dir, { recursive: true, force: true })
  mkdirSync(dir, { recursive: true })
  await tasks.find(t => t.id === id)!.setup(dir)
  return dir
}

for (const id of ['count', 'find', 'edit', 'rename', 'sort', 'sum', 'bug', 'script', 'table', 'clean']) {
  const task = () => tasks.find(t => t.id === id)!
  test(`${id} check rejects untouched files`, async () => {
    assert.equal(typeof (await task().check(await fresh(id, 'a'), '')), 'string')
  })
  test(`${id} check accepts a correct result`, async () => {
    const dir = await fresh(id, 'b')
    const reply = await task().solve(dir)
    assert.equal(await task().check(dir, reply), null)
  })
}
