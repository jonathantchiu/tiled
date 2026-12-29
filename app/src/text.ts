import type { Change } from './types.ts'

/** Shows characters that could hide or reorder part of a command. */
export const visible = (s: string) =>
  s.replace(/[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]/gu, c => (c === '\n' || c === '\t' ? c : `⟨U+${c.codePointAt(0)!.toString(16).toUpperCase().padStart(4, '0')}⟩`))

/** Turns what was typed into a full path. */
export function tidyFolder(typed: string, home: string): string {
  const t = typed.trim()
  const full = t.startsWith('/') ? t : home + '/' + t.replace(/^~(?=\/|$)/, '')
  const parts: string[] = []
  for (const p of full.split('/')) {
    if (p === '..') parts.pop()
    else if (p && p !== '.') parts.push(p)
  }
  return '/' + parts.join('/')
}

/** True for the home folder and every folder that contains it. */
export function tooWide(path: string, home: string): boolean {
  if (!path.trim()) return false
  const end = (p: string) => (p === '/' ? p : p + '/').toLowerCase()
  return end(home).startsWith(end(tidyFolder(path, home)))
}

export const WIDE = 'The model can read almost everything in your home folder without asking, except hidden folders and Library. Undo does not work here. A smaller folder is safer.'

export interface PatchLine {
  kind: 'old' | 'new' | 'same' | 'place'
  text: string
}
export function patchLines(patch: string): PatchLine[] {
  const lines = patch.replace(/\n$/, '').split('\n')
  const start = lines.findIndex(l => l.startsWith('@@'))
  return lines
    .slice(Math.max(start, 0))
    .filter(l => !l.startsWith('\\ No newline'))
    .map(text => ({ kind: text.startsWith('@@') ? 'place' : text.startsWith('-') ? 'old' : text.startsWith('+') ? 'new' : 'same', text }))
}

/** The rows of a list of changes. Every changed or deleted file has its own; large new folders share one. */
export function changeRows(changes: Change[]): { kind: Change['kind']; text: string }[] {
  const inGit = (c: Change) => c.path.split('/').some(part => part.toLowerCase() === '.git')
  const git = changes.filter(inGit).length
  const rest = changes.filter(c => !inGit(c))
  const top = (c: Change) => (c.path.includes('/') ? c.path.slice(0, c.path.indexOf('/')) : '')
  const added = new Map<string, Change[]>()
  for (const c of rest) if (c.kind === 'added') added.set(top(c), [...(added.get(top(c)) ?? []), c])
  const later = (changes: Change[]) => (changes.some(c => c.later) ? ', maybe changed again since' : '')
  const one = (c: Change) => ({ kind: c.kind, text: c.path + later([c]) })
  return [
    ...rest.filter(c => c.kind !== 'added').map(one),
    ...(git ? [{ kind: 'changed' as const, text: `.git (${git} file${git === 1 ? '' : 's'} git uses to track changes)${later(changes.filter(inGit))}` }] : []),
    ...[...added].flatMap(([folder, files]) => (folder && files.length > 10 ? [{ kind: 'added' as const, text: `${folder} (${files.length} files)${later(files)}` }] : files.map(one))),
  ]
}

export const clock = (seconds: number) =>
  seconds < 60 ? `${seconds}s` : `${Math.floor(seconds / 60)}m ${String(seconds % 60).padStart(2, '0')}s`
