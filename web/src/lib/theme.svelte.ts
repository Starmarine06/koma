import { invoke } from '@tauri-apps/api/core'

export type ThemeName = 'dark' | 'light' | 'amoled' | 'system'
export interface Prefs {
  theme: ThemeName
  hue: number
  chroma: number
  density: 'compact' | 'comfortable' | 'spacious'
  poster: number
  radius: number
  sidebar: 'full' | 'compact'
  font: number
  motion: 'on' | 'off'
  fontFamily: 'system' | 'serif' | 'mono' | 'humanist'
  bg: 'gradient' | 'flat'
  contrast: 'normal' | 'high'
}

export const defaults: Prefs = {
  theme: 'dark',
  hue: 195,
  chroma: 0.13,
  density: 'comfortable',
  poster: 156,
  radius: 8,
  sidebar: 'full',
  font: 15,
  motion: 'on',
  fontFamily: 'system',
  bg: 'gradient',
  contrast: 'normal',
}

export const presets = [
  { name: 'Teal', hue: 195 },
  { name: 'Amber', hue: 78 },
  { name: 'Coral', hue: 28 },
  { name: 'Rose', hue: 355 },
  { name: 'Violet', hue: 295 },
  { name: 'Sky', hue: 245 },
  { name: 'Lime', hue: 130 },
] as const

const KEY = 'koma.prefs'
const DENSITY = { compact: 0.78, comfortable: 1, spacious: 1.28 } as const

function clamp(n: number, lo: number, hi: number, fb: number) {
  return Number.isFinite(n) ? Math.min(hi, Math.max(lo, n)) : fb
}

/** Accepts anything stored previously and returns a safe Prefs. */
export function sanitize(raw: unknown): Prefs {
  const r = (typeof raw === 'object' && raw ? raw : {}) as Record<string, unknown>
  const d = defaults
  const pick = <T extends string>(v: unknown, ok: readonly T[], fb: T): T => (ok.includes(v as T) ? (v as T) : fb)
  return {
    theme: pick(r.theme, ['dark', 'light', 'amoled', 'system'], d.theme),
    hue: clamp(Number(r.hue), 0, 360, d.hue),
    chroma: clamp(Number(r.chroma), 0.04, 0.22, d.chroma),
    density: pick(r.density, ['compact', 'comfortable', 'spacious'], d.density),
    poster: clamp(Number(r.poster), 110, 260, d.poster),
    radius: clamp(Number(r.radius), 0, 18, d.radius),
    sidebar: pick(r.sidebar, ['full', 'compact'], d.sidebar),
    font: clamp(Number(r.font), 12, 19, d.font),
    motion: pick(r.motion, ['on', 'off'], d.motion),
    fontFamily: pick(r.fontFamily, ['system', 'serif', 'mono', 'humanist'], d.fontFamily),
    bg: pick(r.bg, ['gradient', 'flat'], d.bg),
    contrast: pick(r.contrast, ['normal', 'high'], d.contrast),
  }
}

function load(): Prefs {
  try {
    return sanitize(JSON.parse(localStorage.getItem(KEY) ?? '{}'))
  } catch {
    return { ...defaults }
  }
}

export const prefs = $state<Prefs>(load())

export function resolvedTheme(): 'dark' | 'light' | 'amoled' {
  if (prefs.theme !== 'system') return prefs.theme
  return window.matchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark'
}

export function apply() {
  const r = document.documentElement
  r.dataset.theme = resolvedTheme()
  r.dataset.motion = prefs.motion
  r.dataset.fontfam = prefs.fontFamily
  r.dataset.bg = prefs.bg
  r.dataset.contrast = prefs.contrast
  r.style.setProperty('--hue', String(prefs.hue))
  r.style.setProperty('--chroma', String(prefs.chroma))
  r.style.setProperty('--radius', prefs.radius + 'px')
  r.style.setProperty('--poster-min', prefs.poster + 'px')
  r.style.setProperty('--font', prefs.font + 'px')
  r.style.setProperty('--d', String(DENSITY[prefs.density]))
}

let timer: number | undefined
export function save() {
  apply()
  const json = JSON.stringify($state.snapshot(prefs))
  localStorage.setItem(KEY, json)
  clearTimeout(timer)
  // mirror into the app database so the choice survives a cleared webview profile
  timer = window.setTimeout(() => invoke('setting_set', { key: 'ui_prefs', value: json }).catch(() => {}), 400)
}

export function reset() {
  Object.assign(prefs, defaults)
  save()
}

/** Restore from the database when the webview has no local copy. */
export async function restoreFromDb() {
  if (localStorage.getItem(KEY)) return
  try {
    const v = await invoke<string | null>('setting_get', { key: 'ui_prefs' })
    if (v) {
      Object.assign(prefs, sanitize(JSON.parse(v)))
      save()
    }
  } catch { /* first run */ }
}

apply()
window.matchMedia('(prefers-color-scheme: light)').addEventListener('change', () => prefs.theme === 'system' && apply())
