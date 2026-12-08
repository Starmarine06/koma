import type { Chapter, Video } from './api'

/** Episode or chapter number from its name, falling back to its place in the list (oldest first). */
export function chapterNumber(c: Chapter, index: number, count: number): number {
  const m = c.name.match(/(?:ep(?:isode)?|chapter|ch|#)?\s*\.?\s*(\d+(?:\.\d+)?)/i)
  if (m) return Math.floor(Number(m[1]))
  return count - index
}

export function fmtDate(ms: number | null): string {
  if (!ms) return ''
  const d = new Date(ms)
  if (Number.isNaN(d.getTime())) return ''
  return d.toLocaleDateString(undefined, { year: 'numeric', month: 'short', day: 'numeric' })
}

/**
 * Choose a stream. A stream the source marks as its pick counts a little, the preferred quality more, and the
 * preferred flavour (subbed or dubbed, judged from the stream's name) most. Ties keep the source's own order.
 */
export function pickVideo(videos: Video[], quality: string, flavour = 'any'): Video | undefined {
  const score = (v: Video) => {
    const t = v.quality.toLowerCase()
    let n = v.preferred ? 1 : 0
    if (quality && quality !== 'auto' && t.includes(quality.toLowerCase())) n += 4
    if (flavour === 'dub' && /\bdub/.test(t)) n += 8
    if (flavour === 'sub' && !/\bdub/.test(t)) n += 8
    return n
  }
  let best: Video | undefined
  let top = -1
  for (const v of videos) if (score(v) > top) { best = v; top = score(v) }
  return best
}

export function errText(e: unknown): string {
  const s = typeof e === 'string' ? e : e instanceof Error ? e.message : JSON.stringify(e)
  return s.replace(/^Error:\s*/, '').split('\n')[0].slice(0, 220)
}

export function clock(sec: number): string {
  const s = Math.max(0, Math.floor(sec))
  const h = Math.floor(s / 3600), m = Math.floor((s % 3600) / 60), r = s % 60
  return (h ? h + ':' + String(m).padStart(2, '0') : String(m)) + ':' + String(r).padStart(2, '0')
}

/** "in 2d 4h", "in 35m", "now". Epoch seconds. */
export function countdown(at: number, now = Date.now() / 1000): string {
  const s = Math.round(at - now)
  if (s <= 60) return 'now'
  const d = Math.floor(s / 86400), h = Math.floor((s % 86400) / 3600), m = Math.floor((s % 3600) / 60)
  if (d > 0) return `in ${d}d ${h}h`
  if (h > 0) return `in ${h}h ${m}m`
  return `in ${m}m`
}

/** "35m ago", "5h ago", "3d ago". Epoch seconds. */
export function ago(at: number, now = Date.now() / 1000): string {
  const s = Math.max(0, Math.round(now - at))
  if (s < 90) return 'just now'
  if (s < 3600) return `${Math.round(s / 60)}m ago`
  if (s < 86400) return `${Math.round(s / 3600)}h ago`
  return `${Math.round(s / 86400)}d ago`
}

const startOfDay = (t: number) => { const d = new Date(t * 1000); d.setHours(0, 0, 0, 0); return d.getTime() / 1000 }
/** Today, Tomorrow, Yesterday, or a weekday and date. Epoch seconds, local time. */
export function dayLabel(at: number, now = Date.now() / 1000): string {
  const diff = Math.round((startOfDay(at) - startOfDay(now)) / 86400)
  if (diff === 0) return 'Today'
  if (diff === 1) return 'Tomorrow'
  if (diff === -1) return 'Yesterday'
  return new Date(at * 1000).toLocaleDateString(undefined, { weekday: 'long', month: 'short', day: 'numeric' })
}
export const timeOfDay = (at: number) => new Date(at * 1000).toLocaleTimeString(undefined, { hour: 'numeric', minute: '2-digit' })
export const dayKey = (at: number) => startOfDay(at)

export function currentSeason(d = new Date()): { season: 'WINTER' | 'SPRING' | 'SUMMER' | 'FALL'; year: number } {
  const m = d.getMonth()
  return { season: m < 3 ? 'WINTER' : m < 6 ? 'SPRING' : m < 9 ? 'SUMMER' : 'FALL', year: d.getFullYear() }
}
export const isoToday = () => { const d = new Date(); return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}` }

/** When the last episode should air, if every episode after the next one comes out weekly. Epoch seconds, or null if unknown. */
export function finishEstimate(next: { episode: number; at: number } | null | undefined, total: number | null | undefined): number | null {
  if (!next || !total || total < next.episode) return null
  return next.at + (total - next.episode) * 7 * 86400
}
/** "Sat, Dec 12, 8:30 PM" in local time. Epoch seconds. */
export const whenText = (at: number) => new Date(at * 1000).toLocaleString(undefined, { weekday: 'short', month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' })
/** "Mar 6, 2027". Epoch seconds. */
export const dateText = (at: number) => new Date(at * 1000).toLocaleDateString(undefined, { month: 'short', day: 'numeric', year: 'numeric' })
