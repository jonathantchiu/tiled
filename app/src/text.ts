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

export const clock = (seconds: number) =>
  seconds < 60 ? `${seconds}s` : `${Math.floor(seconds / 60)}m ${String(seconds % 60).padStart(2, '0')}s`
