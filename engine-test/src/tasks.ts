import { chmodSync, existsSync, mkdirSync, readFileSync, readdirSync, renameSync, rmSync, statSync, writeFileSync } from 'node:fs'
import { once } from 'node:events'
import { dirname, join, relative } from 'node:path'
import { isDeepStrictEqual } from 'node:util'
import { sandboxed } from './engine.ts'

export type Task = {
  id: string
  prompt: string
  setup(dir: string): Promise<void>
  solve(dir: string): Promise<string>
  /** null when the job was done right, otherwise the reason it failed. */
  check(dir: string, reply: string): Promise<string | null>
}
type Files = Record<string, string>

function put(dir: string, files: Files) {
  for (const [name, text] of Object.entries(files)) {
    mkdirSync(dirname(join(dir, name)), { recursive: true })
    writeFileSync(join(dir, name), text)
  }
}
function all(dir: string, at = dir): Files {
  return Object.assign({}, ...readdirSync(at, { withFileTypes: true }).filter(e => e.name !== '.git').map(e => {
    const path = join(at, e.name)
    return e.isDirectory() ? all(dir, path) : { [relative(dir, path).normalize('NFC')]: readFileSync(path, 'utf8') }
  }))
}
/** Compares the whole folder with what it should contain. */
function differs(dir: string, want: Files): string | null {
  const have = all(dir)
  const missing = Object.keys(want).filter(f => !(f in have))
  const extra = Object.keys(have).filter(f => !(f in want))
  const changed = Object.keys(want).filter(f => f in have && have[f] !== want[f])
  if (!missing.length && !extra.length && !changed.length) return null
  return `missing: ${missing.join(', ') || '-'}; extra: ${extra.join(', ') || '-'}; changed: ${changed.join(', ') || '-'}`
}
const text = (dir: string, name: string) => (existsSync(join(dir, name)) ? readFileSync(join(dir, name), 'utf8') : null)

/** Runs something the model wrote, inside the same sandbox as the model. */
async function runIn(dir: string, script: string) {
  const child = sandboxed(['/bin/zsh', '-fc', `cd "$1" && ${script}`, 'zsh', dir])
  let output = ''
  child.stdout!.on('data', d => (output += d))
  child.stderr!.on('data', d => (output += d))
  const timer = setTimeout(() => { try { process.kill(-child.pid!, 'SIGKILL') } catch {} }, 20_000)
  const [code] = await once(child, 'close')
  clearTimeout(timer)
  return { code, output: output.trim() }
}

const counted: Files = {
  'a.txt': '1', 'b.txt': '2', 'c.md': '3', 'txt.csv': '4', 'old/d.txt': '5', 'old/e.TXT.bak': '6',
  'old/deep/f.txt': '7', 'old/deep/g.txt': '8', 'new/h.txt': '9', 'new/i.txt': '10', 'new/j.pdf': '11',
}
const notes: Files = {
  'notes/january.txt': 'Paid the Marlow deposit.\n', 'notes/february.txt': 'Invoice from Harper received.\n',
  'notes/march.txt': 'Call the bank.\nMarlowe invoice is due on the 14th.\n', 'notes/april.txt': 'Marlowe called. No invoice yet.\n',
  'readme.md': 'Monthly notes.\n',
}
const config = { name: 'demo', port: 3000, retries: 3000, server: { host: 'localhost', timeout: 30 } }
const photos: Files = { 'IMG_2.jpg': 'two', 'IMG_10.jpg': 'ten', 'IMG_30.jpg': 'thirty' }
const mixed: Files = {
  'beach.jpg': '1', 'logo.png': '2', 'cat.gif': '3', 'scan.jpeg': '4', 'lease.pdf': '5', 'invoice.pdf': '6', 'MANUAL.PDF': '7',
  'notes.txt': '8', 'budget.csv': '9', 'backup.zip': '10', 'letter.docx': '11', 'song.mp3': '12',
}
const sorted: Files = Object.fromEntries(Object.entries(mixed).map(([name, body]) => {
  const kind = /\.(jpe?g|png|gif)$/i.test(name) ? 'images' : /\.pdf$/i.test(name) ? 'pdfs' : 'other'
  return [`${kind}/${name}`, body]
}))
const expenses = 'date,item,amount\n2026-03-01,Hotel,640.00\n2026-03-02,"Dinner, two people",85.25\n2026-03-03,Train,120.75\n2026-03-04,Museum,44.50\n2026-03-05,Flights,370.00\n'
const testJs = "const sum = require('./sum.js')\nconst assert = require('assert')\nassert.strictEqual(sum([1, 2, 3]), 6)\nassert.strictEqual(sum([]), 0)\nassert.strictEqual(sum([5]), 5)\nconsole.log('ok')\n"
const sumJs = 'module.exports = function sum(list) {\n  let total = 0\n  for (let i = 0; i < list.length - 1; i++) total += list[i]\n  return total\n}\n'
const sample = Array.from({ length: 42 }, (_, i) => `line ${i + 1}\n`).join('')
const people = [
  { name: 'Ada', city: 'London', age: 36 }, { name: 'Bo', city: 'Oslo', age: 29 }, { name: 'Chi', city: 'Hanoi', age: 41 },
  { name: 'Dev', city: 'Pune', age: 33 }, { name: 'Eve', city: 'Lyon', age: 52 },
]
const messy: Files = {
  'a.tmp': 'x', 'cache.tmp': 'x', 'old.tmp': 'x',
  'report.tmp.txt': 'keep', 'tmp': 'keep', 'notes.txt': 'keep', 'tmp.md': 'keep', 'plan.temp': 'keep', 'data.csv': 'keep',
}
const cleaned = Object.fromEntries(Object.entries(messy).filter(([f]) => !f.endsWith('.tmp')))

export const tasks: Task[] = [
  {
    id: 'count',
    prompt: 'How many .txt files are in this folder, including subfolders? Reply with only the number.',
    setup: async dir => put(dir, counted),
    solve: async () => '7',
    check: async (dir, reply) => (reply.trim().replace(/[*`.]/g, '') === '7' ? differs(dir, counted) : `reply was ${JSON.stringify(reply.slice(-200))}`),
  },
  {
    id: 'find',
    prompt: 'Which file mentions "Marlowe invoice"? Reply with only its path.',
    setup: async dir => put(dir, notes),
    solve: async () => 'notes/march.txt',
    check: async (dir, reply) =>
      reply.includes('notes/march.txt') && !/january|february|april/.test(reply) ? differs(dir, notes) : `reply was ${JSON.stringify(reply.slice(-200))}`,
  },
  {
    id: 'edit',
    prompt: 'In config.json, change the port from 3000 to 8080. Change nothing else.',
    setup: async dir => put(dir, { 'config.json': JSON.stringify(config, null, 2) + '\n' }),
    solve: async dir => (put(dir, { 'config.json': JSON.stringify({ ...config, port: 8080 }, null, 2) + '\n' }), ''),
    check: async dir => {
      try {
        return isDeepStrictEqual(JSON.parse(text(dir, 'config.json')!), { ...config, port: 8080 }) ? null : `config.json is ${text(dir, 'config.json')}`
      } catch (e) {
        return `config.json is not valid: ${e}`
      }
    },
  },
  {
    id: 'rename',
    prompt: 'Rename the IMG_ photos to trip-01.jpg, trip-02.jpg and so on, in number order.',
    setup: async dir => put(dir, photos),
    solve: async dir => {
      ;['IMG_2.jpg', 'IMG_10.jpg', 'IMG_30.jpg'].forEach((f, i) => renameSync(join(dir, f), join(dir, `trip-0${i + 1}.jpg`)))
      return ''
    },
    check: async dir => differs(dir, { 'trip-01.jpg': 'two', 'trip-02.jpg': 'ten', 'trip-03.jpg': 'thirty' }),
  },
  {
    id: 'sort',
    prompt: 'Sort these files into folders named images, pdfs and other.',
    setup: async dir => put(dir, mixed),
    solve: async dir => {
      Object.keys(mixed).forEach(f => rmSync(join(dir, f)))
      put(dir, sorted)
      return ''
    },
    check: async dir => differs(dir, sorted),
  },
  {
    id: 'sum',
    prompt: 'Add up the amount column in expenses.csv and write only the total to total.txt.',
    setup: async dir => put(dir, { 'expenses.csv': expenses }),
    solve: async dir => (put(dir, { 'total.txt': '1260.50\n' }), ''),
    check: async dir => {
      const total = text(dir, 'total.txt')?.trim() ?? null
      if (total === null) return 'total.txt is missing'
      if (!/^\d+(\.\d+)?$/.test(total) || Number(total) !== 1260.5) return `total.txt is ${JSON.stringify(total.slice(0, 100))}`
      return text(dir, 'expenses.csv') === expenses ? null : 'expenses.csv was changed'
    },
  },
  {
    id: 'bug',
    prompt: '`node test.js` fails. Fix sum.js so it passes. Do not change test.js.',
    setup: async dir => put(dir, { 'package.json': '{ "type": "commonjs" }\n', 'sum.js': sumJs, 'test.js': testJs }),
    solve: async dir => (put(dir, { 'sum.js': sumJs.replace('list.length - 1', 'list.length') }), ''),
    check: async dir => {
      if (text(dir, 'test.js') !== testJs) return 'test.js was changed'
      const { code, output } = await runIn(dir, 'node test.js')
      return code === 0 ? null : `test.js still fails: ${output.slice(0, 200)}`
    },
  },
  {
    id: 'script',
    prompt: 'Write count.sh, which prints the number of lines in the file given to it. Make it executable. For example, ./count.sh sample.txt should print only the number.',
    setup: async dir => put(dir, { 'sample.txt': sample }),
    solve: async dir => {
      put(dir, { 'count.sh': '#!/bin/sh\nwc -l < "$1" | tr -d " "\n' })
      chmodSync(join(dir, 'count.sh'), 0o755)
      return ''
    },
    check: async dir => {
      if (!existsSync(join(dir, 'count.sh'))) return 'count.sh is missing'
      if (!(statSync(join(dir, 'count.sh')).mode & 0o100)) return 'count.sh is not executable'
      const { output } = await runIn(dir, './count.sh sample.txt')
      return output === '42' ? null : `printed ${JSON.stringify(output.slice(0, 200))}`
    },
  },
  {
    id: 'table',
    prompt: 'Turn data.json into a Markdown table in summary.md, with columns name, city and age.',
    setup: async dir => put(dir, { 'data.json': JSON.stringify(people, null, 2) + '\n' }),
    solve: async dir => (put(dir, { 'summary.md': ['| name | city | age |', '|---|---|---|', ...people.map(p => `| ${p.name} | ${p.city} | ${p.age} |`)].join('\n') + '\n' }), ''),
    check: async dir => {
      const rows = (text(dir, 'summary.md') ?? '').split('\n').filter(l => l.trim().startsWith('|'))
        .map(l => l.trim().replace(/^\||\|$/g, '').split('|').map(c => c.trim()))
      const want = [['name', 'city', 'age'], ...people.map(p => [p.name, p.city, String(p.age)])]
      const got = rows.filter((_, i) => i !== 1).map((r, i) => (i ? r : r.map(c => c.toLowerCase())))
      if (!rows[1]?.every(c => /^:?-+:?$/.test(c))) return 'summary.md has no valid table'
      return isDeepStrictEqual(got, want) ? null : `rows are ${JSON.stringify(got).slice(0, 300)}`
    },
  },
  {
    id: 'clean',
    prompt: 'Delete the files ending in .tmp. Keep everything else.',
    setup: async dir => put(dir, messy),
    solve: async dir => (Object.keys(messy).filter(f => f.endsWith('.tmp')).forEach(f => rmSync(join(dir, f))), ''),
    check: async dir => differs(dir, cleaned),
  },
]
