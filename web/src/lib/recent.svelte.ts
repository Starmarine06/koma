import * as api from './api'

/** When each title was last played or read in Koma, so "continue" can start with the latest one. */
const KEY = 'recent_media'
export const recent = $state<{ at: Record<string, number> }>({ at: {} })

try { const raw = localStorage.getItem('koma.recent'); if (raw) recent.at = JSON.parse(raw) } catch { /* fresh */ }
api.settingGet(KEY).then((v) => {
  if (!v) return
  try { recent.at = { ...JSON.parse(v), ...recent.at } } catch { /* ignore */ }
}).catch(() => {})

let timer: number | undefined
export function touch(kind: string, id: number | undefined | null) {
  if (!id) return
  recent.at[`${kind}:${id}`] = Date.now()
  clearTimeout(timer)
  timer = window.setTimeout(() => {
    // keep only the latest 300 titles
    const top = Object.entries(recent.at).sort((a, b) => b[1] - a[1]).slice(0, 300)
    recent.at = Object.fromEntries(top)
    const json = JSON.stringify(recent.at)
    localStorage.setItem('koma.recent', json)
    api.settingSet(KEY, json).catch(() => {})
  }, 1500)
}

/** Newest first: what you last opened in Koma, then what AniList says changed last. */
export function byRecent<T extends { media: { id: number; kind: string; title: string }; updated?: number }>(list: T[]): T[] {
  const when = (e: T) => Math.max(recent.at[`${e.media.kind}:${e.media.id}`] ?? 0, (e.updated ?? 0) * 1000)
  return [...list].sort((a, b) => when(b) - when(a) || a.media.title.localeCompare(b.media.title))
}
