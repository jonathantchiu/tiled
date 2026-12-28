import '@fontsource/hanken-grotesk/500.css'
import '@fontsource/hanken-grotesk/600.css'
import '@fontsource/sometype-mono/500.css'
import './style.css'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { NAME } from './name.ts'
import { applyTheme, type Theme } from './theme.ts'

document.title = NAME
const app = document.querySelector<HTMLElement>('#app')!
app.innerHTML = `
  <div class="bar" data-tauri-drag-region><div class="chip" id="chip"></div></div>
  <main class="tile chat"></main>`
const chip = app.querySelector<HTMLElement>('#chip')!

function show([theme, error]: [Theme, string | null]) {
  applyTheme(theme, document.documentElement.style)
  chip.textContent = error ? `theme.json: ${error}` : theme.name
}
show(await invoke<[Theme, string | null]>('get_theme'))
await listen<[Theme, string | null]>('theme', e => show(e.payload))
