import * as api from './api'

/** The airing state of any title, fetched in batches as cards scroll into view and kept for an hour. */
export interface Facts { status: string | null; aired: number; total: number | null; at: number }
export const info = $state<Record<number, Facts>>({})
const KEY = 'koma.cardinfo'
const TTL = 3600_000

try {
  const saved = JSON.parse(localStorage.getItem(KEY) ?? '{}') as Record<string, Facts>
  const now = Date.now()
  for (const [k, v] of Object.entries(saved)) if (now - v.at < TTL) info[Number(k)] = v
} catch { /* nothing saved */ }

let queue = new Set<number>()
let timer: number | undefined
const asked = new Set<number>()

export function want(id: number) {
  const have = info[id]
  if (have && Date.now() - have.at < TTL) return
  if (asked.has(id)) return
  asked.add(id)
  queue.add(id)
  clearTimeout(timer)
  timer = window.setTimeout(flush, 40)
}

// one observer for every card (hundreds of separate ones are slow); cards are asked about well before they reach the screen
let io: IntersectionObserver | undefined
const targets = new WeakMap<Element, number>()
export function watchCard(el: Element, id: number) {
  io ??= new IntersectionObserver((es) => {
    for (const e of es) {
      if (!e.isIntersecting) continue
      io!.unobserve(e.target)
      const i = targets.get(e.target)
      if (i) want(i)
    }
  }, { rootMargin: '1400px 700px' })
  targets.set(el, id)
  io.observe(el)
  return () => io?.unobserve(el)
}

async function flush() {
  const ids = [...queue]
  queue = new Set()
  if (!ids.length) return
  try {
    const cards = await api.cardInfo(ids)
    const now = Date.now()
    for (const c of cards) {
      const total = c.episodes ?? c.chapters
      const aired = c.next_airing ? c.next_airing.episode - 1 : c.status === 'FINISHED' ? (total ?? 0) : 0
      info[c.media.id] = { status: c.status, aired, total, at: now }
    }
    persistSoon()
  } catch { ids.forEach((i) => asked.delete(i)) } // try again the next time they show
}

let saveTimer: number | undefined
const persistSoon = () => { clearTimeout(saveTimer); saveTimer = window.setTimeout(persist, 1500) }
function persist() {
  // newest few hundred only, so this stays a small file
  const rows = Object.entries(info).sort((a, b) => b[1].at - a[1].at).slice(0, 400)
  try { localStorage.setItem(KEY, JSON.stringify(Object.fromEntries(rows))) } catch { /* full: skip */ }
}

export type Tone = 'live' | 'done' | 'soon' | 'warn'
const ANIME: Record<string, [string, Tone]> = { FINISHED: ['Finished', 'done'], RELEASING: ['Airing', 'live'], NOT_YET_RELEASED: ['Upcoming', 'soon'], HIATUS: ['On hiatus', 'warn'], CANCELLED: ['Cancelled', 'warn'] }
const MANGA: Record<string, [string, Tone]> = { ...ANIME, RELEASING: ['Releasing', 'live'] }

/** The tag for a poster: "Airing · ep 8/12", "Finished", and so on. */
export function statusBadge(status: string | null | undefined, kind: api.Kind, aired = 0, total: number | null = null): { text: string; tone: Tone } | undefined {
  const hit = status ? (kind === 'manga' ? MANGA : ANIME)[status] : undefined
  if (!hit) return undefined
  const prog = status === 'RELEASING' && kind === 'anime' && aired ? ` · ep ${total ? `${aired}/${total}` : aired}` : ''
  return { text: hit[0] + prog, tone: hit[1] }
}
