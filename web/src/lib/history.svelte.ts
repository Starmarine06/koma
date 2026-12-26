import * as api from './api'

/** What was actually played or read in Koma, newest first: the source for Home's Continue shelves. */
export interface Entry { id: number; kind: api.Kind; title: string; cover: string | null; label: string; fraction: number; at: number; number?: number; url?: string }
const LS = 'koma.history'
export const history = $state<{ items: Entry[] }>({ items: [] })

// titles taken off Continue, with when: they come back once something newer happens to them
const DISMISS = 'koma.dismissed'
export const dismissed = $state<{ at: Record<string, number> }>({ at: {} })
const newest = (a: Record<string, number>, b: Record<string, number>) => {
  const out = { ...a }
  for (const [k, v] of Object.entries(b)) out[k] = Math.max(out[k] ?? 0, v)
  return out
}
try { const raw = localStorage.getItem(DISMISS); if (raw) dismissed.at = newest(dismissed.at, JSON.parse(raw)) } catch { /* fresh */ }
api.settingGet('continue_dismissed').then((v) => { if (v) try { dismissed.at = newest(dismissed.at, JSON.parse(v)) } catch { /* ignore */ } }).catch(() => {})
/** Dismissed at or after `at`: the last thing that happened to the title is older than the dismissal. */
export const dismissedAfter = (kind: api.Kind, id: number, at: number) => {
  const d = dismissed.at[kind + id]
  return d !== undefined && d >= at
}
function saveDismissed() {
  // keep the newest 500 so the list never grows without limit
  const top = Object.entries(dismissed.at).sort((a, b) => b[1] - a[1]).slice(0, 500)
  dismissed.at = Object.fromEntries(top)
  const json = JSON.stringify(dismissed.at)
  localStorage.setItem(DISMISS, json)
  api.settingSet('continue_dismissed', json).catch(() => {})
}
export function dismissContinue(kind: api.Kind, id: number) {
  dismissed.at[kind + id] = Date.now()
  history.items = history.items.filter((x) => !(x.id === id && x.kind === kind))
  saveDismissed()
  save()
}

function load(raw: string | null | undefined) {
  if (!raw) return
  try {
    const a = JSON.parse(raw)
    if (Array.isArray(a)) {
      const merged = [...history.items, ...a.filter((x: Entry) => x && x.id && x.title && !dismissedAfter(x.kind, x.id, x.at))]
      const seen = new Set<string>()
      history.items = merged.sort((x, y) => y.at - x.at).filter((e) => { const k = e.kind + e.id; if (seen.has(k)) return false; seen.add(k); return true }).slice(0, 60)
    }
  } catch { /* start fresh */ }
}
load(localStorage.getItem(LS))
api.settingGet('watch_history').then(load).catch(() => {})

let timer: number | undefined
const finishedAt = new Map<string, number>()
function save() {
  clearTimeout(timer)
  timer = window.setTimeout(() => {
    const json = JSON.stringify($state.snapshot(history.items))
    localStorage.setItem(LS, json)
    api.settingSet('watch_history', json).catch(() => {})
  }, 600)
}
/** The last episode or chapter is done: drop the title from Continue, and ignore the credits' final position updates. */
export function finish(kind: api.Kind, id: number, number: number) {
  finishedAt.set(kind + id, number)
  history.items = history.items.filter((x) => !(x.id === id && x.kind === kind))
  save()
}
export function record(media: { id: number; kind: api.Kind; title: string; cover_url: string | null } | null | undefined, label: string, fraction: number, at?: { number: number; url: string }) {
  if (!media || !media.id) return
  if (at && finishedAt.get(media.kind + media.id) === at.number) return
  const e: Entry = { id: media.id, kind: media.kind, title: media.title, cover: media.cover_url, label, fraction: Math.max(0, Math.min(1, fraction)), at: Date.now(), number: at?.number, url: at?.url }
  history.items = [e, ...history.items.filter((x) => !(x.id === e.id && x.kind === e.kind))].slice(0, 60)
  clearTimeout(timer)
  timer = window.setTimeout(() => {
    const json = JSON.stringify($state.snapshot(history.items))
    localStorage.setItem(LS, json)
    api.settingSet('watch_history', json).catch(() => {})
  }, 1200)
}
export const lastFor = (kind: api.Kind, id: number) => history.items.find((e) => e.kind === kind && e.id === id)
export const recentOf = (kind: api.Kind) => history.items.filter((e) => e.kind === kind)
