import * as api from './api'

/** One finished episode or chapter, written when it is watched or read in Koma. Feeds the yearly recap. */
export interface Played { id: number; kind: api.Kind; title: string; cover: string | null; number: number; minutes: number; at: number }

const LS = 'koma.activity'
const KEY = 'activity_log'
const MAX = 20000
export const activity = $state<{ items: Played[] }>({ items: [] })

function merge(raw: string | null | undefined) {
  if (!raw) return
  try {
    const a = JSON.parse(raw)
    if (!Array.isArray(a)) return
    const seen = new Set(activity.items.map((x) => `${x.kind}${x.id}:${x.number}:${x.at}`))
    for (const x of a as Played[]) {
      if (!x || !x.id || !x.at) continue
      const k = `${x.kind}${x.id}:${x.number}:${x.at}`
      if (!seen.has(k)) { seen.add(k); activity.items.push(x) }
    }
    activity.items.sort((x, y) => x.at - y.at)
  } catch { /* start fresh */ }
}
merge(localStorage.getItem(LS))
api.settingGet(KEY).then(merge).catch(() => {})

let timer: number | undefined
function save() {
  clearTimeout(timer)
  timer = window.setTimeout(() => {
    const json = JSON.stringify($state.snapshot(activity.items))
    try { localStorage.setItem(LS, json) } catch { /* the database copy is the real one */ }
    api.settingSet(KEY, json).catch(() => {})
  }, 800)
}

/** Records one episode (minutes of video) or chapter. The same one twice within six hours counts once. */
export function logPlayed(media: { id: number; kind: api.Kind; title: string; cover_url: string | null } | null | undefined, number: number, minutes: number) {
  if (!media || !media.id || !(number > 0)) return
  const now = Date.now()
  if (activity.items.some((x) => x.id === media.id && x.kind === media.kind && x.number === number && now - x.at < 6 * 3600 * 1000)) return
  activity.items.push({ id: media.id, kind: media.kind, title: media.title, cover: media.cover_url, number, minutes: Math.max(0, Math.round(minutes)), at: now })
  if (activity.items.length > MAX) activity.items.splice(0, activity.items.length - MAX)
  save()
}
