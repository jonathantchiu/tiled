import type { Bridge } from './bridge.ts'
import { button, el } from './dom.ts'
import { explain, problemOf } from './state.ts'
import { visible } from './text.ts'
import type { Change, Listing } from './types.ts'

const join = (folder: string, name: string) => (folder ? `${folder}/${name}` : name)

export interface Row {
  path: string
  name: string
  depth: number
  kind: 'folder' | 'file' | 'note'
  open: boolean
}

/** The rows of the tree, from what is known about the opened folders. */
export function rows(known: ReadonlyMap<string, Listing | string>, open: ReadonlySet<string>, folder = '', depth = 0): Row[] {
  const note = (name: string): Row => ({ path: folder, name, depth, kind: 'note', open: false })
  const list = known.get(folder)
  if (list === undefined) return []
  if (typeof list === 'string') return [note(list)]
  if (!list.items.length) return [note('empty')]
  const out = list.items.flatMap((i): Row[] => {
    const path = join(folder, i.name)
    const row: Row = { path, name: i.name, depth, kind: i.folder ? 'folder' : 'file', open: i.folder && open.has(path) }
    return row.open ? [row, ...rows(known, open, path, depth + 1)] : [row]
  })
  return list.more ? [...out, note(`and ${list.more} more`)] : out
}

export const bytes = (n: number) => (n < 1000 ? `${n} bytes` : n < 1e6 ? `${Math.round(n / 1000)} KB` : `${(n / 1e6).toFixed(1)} MB`)

interface Tree {
  known: Map<string, Listing | string>
  open: Set<string>
  shown: string | null
}

export interface Files {
  element: HTMLElement
  /** `dir` is null for a chat without a folder. */
  show(dir: string | null, name: string, changes: Change[]): void
  /** Looks at the disk again. */
  refresh(): void
}

export function filesPane(bridge: Bridge, say: (text: string) => void, hide: HTMLElement): Files {
  const trees = new Map<string, Tree>()
  let dir: string | null = null
  let marks = new Map<string, string>()
  let drawn = ''
  let picture = ''

  const name = el('span')
  const list = el('div', 'tree')
  const view = el('div', 'view')
  view.hidden = true
  const element = el('section', 'tile files-pane', el('h2', '', name, hide), list, view)
  element.setAttribute('aria-label', 'Files')
  const words = (e: unknown) => explain(problemOf(e), '').text

  async function read(root: string, path: string) {
    const tree = trees.get(root)!
    tree.known.set(path, await bridge.listFiles(root, path).catch(words))
    if (root === dir) draw()
  }
  async function refresh() {
    const root = dir
    if (!root) return
    const tree = trees.get(root)!
    // Only folders that can be seen: a folder inside a closed one waits until that opens.
    const seen = rows(tree.known, tree.open).filter(r => r.open).map(r => r.path)
    await Promise.all(['', ...seen].map(path => read(root, path)))
    // The shown file may have changed too. It is only drawn again then, so that it keeps its place.
    const path = tree.shown
    const old = view.querySelector('pre')
    if (!path || !old) return
    const fresh = await content(root, path).catch(() => null)
    if (root === dir && tree.shown === path && old.isConnected && fresh && fresh.textContent !== old.textContent) old.replaceWith(fresh)
  }

  function draw() {
    const tree = dir ? trees.get(dir) : null
    const all = tree ? rows(tree.known, tree.open) : []
    const now = JSON.stringify([dir, all, [...marks], tree?.shown])
    if (now === drawn) return
    drawn = now
    const [top, focus] = [list.scrollTop, (document.activeElement as HTMLElement | null)?.dataset.path]
    list.replaceChildren(...(dir ? all.map(row) : [el('p', 'c-dim', 'This chat has no folder.')]))
    list.scrollTop = top
    if (focus !== undefined) [...list.querySelectorAll<HTMLElement>('[data-path]')].find(e => e.dataset.path === focus)?.focus({ preventScroll: true })
  }
  function row(r: Row): HTMLElement {
    const indent = `${10 + r.depth * 16}px`
    if (r.kind === 'note') {
      const e = el('p', 'c-dim', r.name)
      e.style.paddingLeft = indent
      return e
    }
    const root = dir!
    const tree = trees.get(root)!
    const b = button('leaf ' + r.kind, '', () => {
      if (r.kind === 'file') return void preview(root, r.path)
      if (!tree.open.delete(r.path)) {
        tree.open.add(r.path)
        void read(root, r.path)
      }
      draw()
    })
    if (r.kind === 'folder') {
      b.append(el('i', 'tri' + (r.open ? '' : ' shut')))
      b.setAttribute('aria-expanded', String(r.open))
    } else b.ondblclick = () => void open(root, r.path)
    b.append(el('span', '', visible(r.name)))
    const mark = marks.get(r.path)
    if (mark) b.append(el('em', '', mark))
    if (r.path === tree.shown) b.classList.add('on')
    b.dataset.path = r.path
    b.title = visible(r.name)
    b.style.paddingLeft = indent
    return b
  }

  async function open(root: string, path: string) {
    try {
      if (!(await bridge.openFile(root, path))) say('This file could run something, so it is only shown in Finder.')
    } catch (e) {
      say(words(e))
    }
  }
  function close() {
    view.hidden = true
    view.replaceChildren()
    URL.revokeObjectURL(picture)
    if (dir) trees.get(dir)!.shown = null
    draw()
  }
  async function preview(root: string, path: string) {
    trees.get(root)!.shown = path
    draw()
    const body = await content(root, path).catch(e => el('p', 'c-dim', words(e)))
    // Another file or folder may have been chosen meanwhile.
    if (root !== dir || trees.get(root)!.shown !== path) return
    const title = el('span', '', visible(path.split('/').pop()!))
    title.title = visible(path)
    const shut = button('', '×', close)
    shut.setAttribute('aria-label', 'Close the preview')
    view.replaceChildren(el('h2', '', title, button('', 'open', () => void open(root, path)), shut), body)
    view.hidden = false
    list.querySelector('.on')?.scrollIntoView({ block: 'nearest' })
  }
  async function content(root: string, path: string): Promise<HTMLElement> {
    const p = await bridge.previewFile(root, path)
    if (p.kind === 'other') return el('p', 'c-dim', `No preview. ${bytes(p.bytes)}.`)
    if (p.kind === 'text') return el('pre', '', p.text ? visible(p.text) : 'empty', p.cut && el('p', 'c-dim', 'Only the start is shown.'))
    const type = path.toLowerCase().endsWith('.svg') ? { type: 'image/svg+xml' } : {}
    const url = URL.createObjectURL(new Blob([await bridge.picture(root, path)], type))
    URL.revokeObjectURL(picture)
    picture = url
    const img = el('img')
    img.alt = path
    img.src = url
    return img
  }

  return {
    element,
    refresh: () => void refresh(),
    show(next, title, changes) {
      name.textContent = title
      name.title = title
      marks = new Map(changes.filter(c => c.kind !== 'deleted').map(c => [c.path, c.kind === 'added' ? 'new' : 'changed']))
      if (next !== dir) {
        dir = next
        view.hidden = true
        view.replaceChildren()
        if (dir) {
          if (!trees.has(dir)) trees.set(dir, { known: new Map(), open: new Set(), shown: null })
          trees.get(dir)!.shown = null
          void refresh()
        }
      }
      draw()
    },
  }
}
