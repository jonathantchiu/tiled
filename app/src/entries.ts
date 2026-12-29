import { button, el, rich } from './dom.ts'
import type { Entry } from './state.ts'
import { changeRows, clock, patchLines, visible } from './text.ts'
import type { Answer, Change } from './types.ts'

export interface Actions {
  model(): string
  noUndo(): string | null
  openLink(url: string): void
  /** Resolves to an error to show inside the request, or null. */
  answer(id: string, answer: Answer): Promise<string | null>
  askUndo(): void
  undo(expected: Change[]): void
  keep(): void
}

const lines = (s: string) => s.replace(/\n$/, '').split('\n').length
const many = (n: number, one: string) => `${n} ${one}${n === 1 ? '' : 's'}`

function output(text: string): HTMLElement | null {
  if (!text.trim()) return null
  if (lines(text) <= 3 && text.length <= 300) return el('pre', '', text)
  return el('details', '', el('summary', '', many(lines(text), 'line')), el('pre', '', text))
}

function changeList(changes: Change[], words: Record<Change['kind'], string>): HTMLElement {
  const list = el('ul', 'files', ...changeRows(changes).map(c => el('li', '', el('span', c.kind, words[c.kind]), ' ' + visible(c.text))))
  return list
}

/** A block that scrolls when it is long. It has `data-seen` once all of it was on screen, and says how much is not. */
function exact(block: HTMLElement): HTMLElement[] {
  const more = el('p', 'c-dim')
  const look = () => {
    if (!block.clientHeight) return
    const left = block.scrollHeight - block.scrollTop - block.clientHeight
    if (left < 4) block.dataset.seen = ''
    more.hidden = left < 4
    more.textContent = `${many(Math.ceil(left / parseFloat(getComputedStyle(block).lineHeight)), 'more line')} below${'seen' in block.dataset ? '' : ' · y scrolls down first'}`
  }
  more.hidden = true
  block.onscroll = look
  new ResizeObserver(look).observe(block)
  return [block, more]
}

function askBox(e: Extract<Entry, { kind: 'ask' }>, does: Actions): HTMLElement {
  const { ask } = e
  const box = el('div', 'ask', el('b', '', visible(ask.title)))
  box.setAttribute('role', 'group')
  box.setAttribute('aria-label', ask.title)
  for (const d of ask.detail) box.append(...exact(el('pre', 'exact', visible(d))))
  if (ask.patch) box.append(...exact(el('div', 'exact patch', ...patchLines(ask.patch).map(l => el('div', l.kind, visible(l.text))))))
  if (ask.files.length > 1) box.append(el('p', '', 'Files: ' + visible(ask.files.join(', '))))
  if (ask.warning) box.append(el('p', 'warn', visible(ask.warning)))
  if (does.noUndo() && ask.canChange) box.append(el('p', 'warn', `Undo is not available: ${does.noUndo()}.`))
  const error = el('p', 'warn')
  error.setAttribute('role', 'alert')

  const reply = async (answer: Answer) => {
    const all = [...box.querySelectorAll('button')]
    if (all.some(b => b.disabled)) return
    for (const b of all) b.disabled = true
    const problem = await does.answer(ask.id, answer)
    if (!problem) return
    error.textContent = problem
    for (const b of all) b.disabled = false
  }
  const why = el('input', 'path')
  why.placeholder = 'why, or what to do instead'
  why.setAttribute('aria-label', 'Reason for denying')
  why.onkeydown = k => {
    if (k.isComposing) return
    if (k.key === 'Enter' && why.value.trim()) void reply({ kind: 'deny', reason: why.value.trim() })
    if (k.key === 'Escape') reasons.hidden = true
  }
  const reasons = el('div', 'row', why, button('', 'deny', () => void reply({ kind: 'deny', reason: why.value.trim() || null })))
  reasons.hidden = true

  const row = el('div', 'row answers')
  const allow = button('y', '', () => void reply({ kind: 'allow' }))
  allow.append(el('kbd', '', 'y'), 'allow')
  const deny = button('n', '', () => void reply({ kind: 'deny', reason: null }))
  deny.append(el('kbd', '', 'n'), 'deny')
  row.append(allow, deny)
  row.append(button('quiet', 'deny and say why', () => {
    reasons.hidden = !reasons.hidden
    if (!reasons.hidden) why.focus()
  }))
  if (ask.canAllowEdits) row.append(button('quiet', 'allow edits in this chat', () => void reply({ kind: 'allowEdits' })))
  box.append(error, row, reasons)
  return box
}

function undoBox(e: Extract<Entry, { kind: 'undo' }>, does: Actions): HTMLElement {
  if (e.stage === 'confirm') {
    if (!e.preview.length) return el('div', 'undo', el('b', '', 'Nothing is left to change back.'), el('div', 'row', button('', 'ok', does.keep)))
    const words = { changed: 'goes back', deleted: 'comes back', added: 'moves out' }
    const moved = e.preview.some(c => c.kind === 'added') && el('p', '', 'New files move to an "undone" folder. They are not deleted.')
    const later = e.preview.some(c => c.later) && el('p', 'warn', 'Some files may have changed again since this reply. Those later changes go too.')
    const row = el('div', 'row', button('y', 'change back', () => does.undo(e.preview)), button('', 'keep as it is', does.keep))
    return el('div', 'undo', el('b', '', 'This will change back:'), changeList(e.preview, words), moved, later, row)
  }
  if (e.stage === 'busy') return el('div', 'undo', el('b', '', 'Changing files back…'))
  const title = e.undone ? 'Changed back.' : `${many(e.changes.length, 'file')} changed`
  const list = e.undone ? null : changeList(e.changes, { changed: 'changed', deleted: 'deleted', added: 'new' })
  return el('div', 'undo', el('b', '', title), list, e.stage === 'offer' && el('div', 'row', button('', e.undone ? 'bring the changes back' : 'undo', does.askUndo)))
}

export function draw(e: Entry, does: Actions): HTMLElement {
  switch (e.kind) {
    case 'you':
      return el('div', 'm', el('span', 'who you', 'you', !!e.skill && el('span', 'tag', '/' + e.skill)), !!e.text && el('p', '', e.text))
    case 'text':
      return el('div', 'm', el('span', 'who ai', does.model()), ...rich(e.text, does.openLink))
    case 'thinking': {
      const title = e.seconds === null ? 'thinking' : e.seconds ? `thought for ${clock(e.seconds)}` : 'thought briefly'
      return el('details', 'think', el('summary', '', title), el('p', '', e.text.trim()))
    }
    case 'tool': {
      const box = el('div', 'cmd' + (e.ok === null ? ' busy' : e.ok ? '' : ' bad'), el('pre', '', visible(e.label)))
      const out = e.output === null ? null : output(e.output)
      if (out) box.append(out)
      return box
    }
    case 'ask':
      return askBox(e, does)
    case 'answered': {
      // The command itself is right above, in the step it belongs to.
      const what = e.ask.kind === 'command' ? '' : ': ' + visible(e.ask.title.slice(0, 1).toLowerCase() + e.ask.title.slice(1).replace(/\?$/, ''))
      return el('div', 'note', (e.allowed ? 'allowed' : 'not allowed') + what)
    }
    case 'undo':
      return undoBox(e, does)
    case 'note':
      return el('div', 'note' + (e.bad ? ' bad' : ''), e.text)
  }
}
