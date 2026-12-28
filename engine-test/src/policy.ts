import { readdirSync, realpathSync, statSync } from 'node:fs'
import { basename, isAbsolute, join, relative, resolve } from 'node:path'
import type { Permission } from './api.ts'

// Any spelling: Mac disks usually treat .ENV and .env as the same file.
const isEnv = (path: string) => /\.env/i.test(basename(path)) && basename(path) !== '.env.example'

/** True when `path` really is inside `dir` after following shortcuts, and is not a .env file. */
function safePath(dir: string, path: string): boolean {
  try {
    const real = realpathSync(resolve(dir, path))
    const rel = relative(realpathSync(dir), real)
    return !isAbsolute(rel) && rel.split('/')[0] !== '..' && !isEnv(real) && !isEnv(path)
  } catch {
    return false // missing or unreadable: let the person decide
  }
}

/** True when a content search of `path` could print a .env file. OpenCode searches hidden files by default. */
function couldShowEnv(path: string, include: unknown): boolean {
  const extension = typeof include === 'string' ? include.match(/^\*(\.\w+)$/)?.[1] : undefined
  let left = 20_000 // very large folders: ask instead of walking them
  const walk = (dir: string): boolean =>
    readdirSync(dir, { withFileTypes: true }).some(e => {
      if (--left < 0) return true
      if (e.isDirectory()) return e.name !== '.git' && walk(join(dir, e.name))
      return isEnv(e.name) && (!extension || e.name.endsWith(extension))
    })
  try {
    return statSync(path).isDirectory() && walk(path)
  } catch {
    return true
  }
}

/** Read-only requests that may be answered `once` without asking the person. */
export function autoAllow(dir: string, p: Permission): boolean {
  if (p.action === 'read') return p.resources.length > 0 && p.resources.every(r => safePath(dir, r))
  if (p.action === 'grep' || p.action === 'glob') {
    const path = p.metadata?.path ?? p.metadata?.root
    if (typeof path !== 'string' || !safePath(dir, path)) return false
    if (p.action === 'grep') return !couldShowEnv(resolve(dir, path), p.metadata?.include)
    return p.resources.every(r => !isAbsolute(r) && !r.split('/').includes('..'))
  }
  return false
}
