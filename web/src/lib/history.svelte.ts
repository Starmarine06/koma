import * as api from './api'

/** What was actually played or read in Koma, newest first: the source for Home's Continue shelves. */
export interface Entry { id: number; kind: api.Kind; title: string; cover: string | null; label: string; fraction: number; at: number; number?: number; url?: string }
const LS = 'koma.history'
export const history = $state<{ items: Entry[] }>({ items: [] })

function load(raw: string | null | undefined) {
  if (!raw) return
  try {
    const a = JSON.parse(raw)
    if (Array.isArray(a)) {
      const merged = [...history.items, ...a.filter((x: Entry) => x && x.id && x.title)]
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
