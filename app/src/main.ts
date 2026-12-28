import '@fontsource/hanken-grotesk/500.css'
import '@fontsource/hanken-grotesk/600.css'
import '@fontsource/sometype-mono/500.css'
import './style.css'
import { app } from './bridge.ts'
import { NAME } from './name.ts'
import { applyTheme, type Theme } from './theme.ts'
import { page } from './view.ts'
import { wall } from './wall.ts'

document.title = NAME
const inApp = '__TAURI_INTERNALS__' in window
const bridge = import.meta.env.DEV && !inApp ? (await import('./fake.ts')).fake : app

const themeError = document.createElement('div')
themeError.className = 'theme-error'
function show(theme: Theme, error: string | null) {
  applyTheme(theme, document.documentElement.style)
  themeError.textContent = error ? `theme.json: ${error}` : ''
  themeError.hidden = !error
}
const hello = await bridge.hello()
show(hello.theme, hello.themeError)
bridge.onTheme(show)
document.body.prepend(wall())
document.body.append(themeError)
page(document.querySelector<HTMLElement>('#app')!, bridge, hello)
