import * as api from './api'

export type Scope = 'app' | 'player' | 'reader'
export interface Action { id: string; label: string; group: string; scope: Scope; keys: string[] }

const A = (scope: Scope, group: string, rows: [string, string, string[]][]): Action[] =>
  rows.map(([id, label, keys]) => ({ id, label, group, scope, keys }))

const pct = Array.from({ length: 10 }, (_, n): [string, string, string[]] => [`p-pct${n}`, `Jump to ${n * 10}%`, [String(n)]])

/** Every keyboard action in Koma, with its default keys. Anything here can be rebound in Settings. */
export const ACTIONS: Action[] = [
  ...A('app', 'Navigation', [
    ['search', 'Search', ['Ctrl+k', '/']],
    ['go-home', 'Go to Home', ['Ctrl+1']],
    ['go-library', 'Go to Library', ['Ctrl+2']],
    ['go-browse', 'Go to Browse', ['Ctrl+3']],
    ['go-discover', 'Go to Discover', ['Ctrl+4']],
    ['go-chart', 'Go to Chart', ['Ctrl+5']],
    ['go-films', 'Go to Films', ['Ctrl+6']],
    ['go-downloads', 'Go to Downloads', ['Ctrl+7']],
    ['go-recap', 'Go to Recap', ['Ctrl+8']],
    ['go-settings', 'Go to Settings', ['Ctrl+9', 'Ctrl+,']],
    ['back', 'Go back', ['Alt+ArrowLeft', 'Escape']],
    ['forward', 'Go forward', ['Alt+ArrowRight']],
    ['sidebar', 'Widen or narrow the sidebar', ['Ctrl+b']],
  ]),
  ...A('player', 'Player: playback', [
    ['p-toggle', 'Play or pause', ['Space', 'k']],
    ['p-seek-fwd', 'Seek forward (short)', ['ArrowRight']],
    ['p-seek-back', 'Seek back (short)', ['ArrowLeft']],
    ['p-seek-fwd-big', 'Seek forward 30 s', ['Shift+ArrowRight']],
    ['p-seek-back-big', 'Seek back 30 s', ['Shift+ArrowLeft']],
    ['p-skip-fwd', 'Skip forward (button length)', ['l']],
    ['p-skip-back', 'Skip back (button length)', ['j']],
    ['p-start', 'Jump to the start', ['Home']],
    ['p-end', 'Jump to the end', ['End']],
    ['p-frame-fwd', 'Step one frame forward (paused)', ['.']],
    ['p-frame-back', 'Step one frame back (paused)', [',']],
    ['p-speed-up', 'Faster', ['>']],
    ['p-speed-down', 'Slower', ['<']],
    ['p-speed-reset', 'Normal speed', ['Backspace']],
    ['p-skip-intro', 'Skip opening or ending', ['s', 'Tab']],
    ['p-next', 'Next episode', ['n']],
    ['p-prev', 'Previous episode', ['p']],
    ...pct,
  ]),
  ...A('player', 'Player: picture and sound', [
    ['p-vol-up', 'Volume up', ['ArrowUp']],
    ['p-vol-down', 'Volume down', ['ArrowDown']],
    ['p-mute', 'Mute', ['m']],
    ['p-fullscreen', 'Full screen', ['f']],
    ['p-pip', 'Picture in picture', ['i']],
    ['p-shot', 'Screenshot', ['Shift+s']],
    ['p-subs', 'Subtitles on or off', ['c']],
    ['p-sub-earlier', 'Subtitles earlier', ['z']],
    ['p-sub-later', 'Subtitles later', ['x']],
  ]),
  ...A('player', 'Player: menus', [
    ['p-episodes', 'Episode list', ['e']],
    ['p-menu-subs', 'Subtitle menu', ['v']],
    ['p-menu-settings', 'Quality and speed menu', ['o']],
    ['p-help', 'Show shortcuts', ['?', 'F1']],
    ['p-close', 'Close menu, leave full screen, close player', ['Escape']],
  ]),
  ...A('reader', 'Reader', [
    ['r-right', 'Arrow to the right (turns the page in the reading direction)', ['ArrowRight']],
    ['r-left', 'Arrow to the left', ['ArrowLeft']],
    ['r-next-page', 'Next page', ['PageDown', 'Space']],
    ['r-prev-page', 'Previous page', ['PageUp', 'Shift+Space']],
    ['r-scroll-down', 'Scroll down (long strip)', ['ArrowDown']],
    ['r-scroll-up', 'Scroll up (long strip)', ['ArrowUp']],
    ['r-next-chapter', 'Next chapter', [']']],
    ['r-prev-chapter', 'Previous chapter', ['[']],
    ['r-mode', 'Switch pages / long strip', ['m']],
    ['r-first', 'First page', ['Home']],
    ['r-last', 'Last page', ['End']],
    ['r-close', 'Close the reader', ['Escape']],
  ]),
]

const byId = new Map(ACTIONS.map((a) => [a.id, a]))
const LS = 'koma.keys'
/** Only what the user changed: action id -> keys. */
export const keymap = $state<{ custom: Record<string, string[]> }>({ custom: {} })

try { const raw = localStorage.getItem(LS); if (raw) keymap.custom = clean(JSON.parse(raw)) } catch { /* defaults */ }
api.settingGet('keybindings').then((v) => { if (v) { try { keymap.custom = clean(JSON.parse(v)); localStorage.setItem(LS, v) } catch { /* ignore */ } } }).catch(() => {})

function clean(o: unknown): Record<string, string[]> {
  const out: Record<string, string[]> = {}
  if (o && typeof o === 'object') for (const [k, v] of Object.entries(o)) if (byId.has(k) && Array.isArray(v)) out[k] = v.filter((x) => typeof x === 'string')
  return out
}

let timer: number | undefined
function persist() {
  const json = JSON.stringify($state.snapshot(keymap.custom))
  localStorage.setItem(LS, json)
  clearTimeout(timer)
  timer = window.setTimeout(() => api.settingSet('keybindings', json).catch(() => {}), 300)
}

export const keysOf = (id: string): string[] => keymap.custom[id] ?? byId.get(id)?.keys ?? []
export const isCustom = (id: string) => id in keymap.custom

export function setKeys(id: string, keys: string[]) {
  const def = byId.get(id)?.keys ?? []
  if (keys.length === def.length && keys.every((k, i) => k === def[i])) delete keymap.custom[id]
  else keymap.custom[id] = keys
  persist()
}
export function resetAction(id: string) { delete keymap.custom[id]; persist() }
export function resetAll() { keymap.custom = {}; persist() }

/** The action in the same scope that already uses this key, if any. */
export function owner(scope: Scope, combo: string, except?: string): Action | undefined {
  return ACTIONS.find((a) => a.scope === scope && a.id !== except && keysOf(a.id).includes(combo))
}

const MODS = new Set(['Control', 'Shift', 'Alt', 'Meta', 'AltGraph', 'CapsLock'])
/** "Ctrl+Shift+ArrowLeft"-style name for a key press, or null for a bare modifier. */
export function combo(e: KeyboardEvent): string | null {
  if (MODS.has(e.key)) return null
  let k = e.key === ' ' ? 'Space' : e.key
  const letter = k.length === 1 && k.toLowerCase() !== k.toUpperCase()
  if (k.length === 1) k = k.toLowerCase()
  const parts: string[] = []
  if (e.ctrlKey || e.metaKey) parts.push('Ctrl')
  if (e.altKey) parts.push('Alt')
  if (e.shiftKey && (k.length > 1 || letter)) parts.push('Shift')
  parts.push(k)
  return parts.join('+')
}

/** Which action in this scope the key press triggers. */
export function actionFor(scope: Scope, e: KeyboardEvent): string | undefined {
  const c = combo(e)
  if (!c) return undefined
  return ACTIONS.find((a) => a.scope === scope && keysOf(a.id).includes(c))?.id
}

const NAMES: Record<string, string> = { ArrowLeft: '←', ArrowRight: '→', ArrowUp: '↑', ArrowDown: '↓', Escape: 'Esc', Backspace: '⌫', PageDown: 'Page Down', PageUp: 'Page Up' }
export function pretty(c: string): string {
  return c.split('+').map((p) => NAMES[p] ?? (p.length === 1 ? p.toUpperCase() : p)).join(' + ')
}
/** First key of an action, for hints next to buttons. */
export const hint = (id: string) => { const k = keysOf(id)[0]; return k ? pretty(k) : '' }
