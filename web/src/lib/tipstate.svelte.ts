import * as api from './api'
import { countdown } from './util'
import { matches } from './match.svelte'
import { cards, type Fact } from './behavior.svelte'

// the newest 200 lookups are kept; older ones are fetched again if the pointer comes back to them
const cache = new Map<string, Promise<api.MediaDetail>>()
function remember(k: string, p: Promise<api.MediaDetail>) {
  cache.set(k, p)
  if (cache.size > 200) cache.delete(cache.keys().next().value!)
}
const plain = (t: string) => t.replace(/~!.*?!~/gs, '').replace(/<br\s*\/?>/gi, ' ').replace(/<[^>]+>/g, '').replace(/\s+/g, ' ').trim()
const nice = (s?: string | null) => (s ? s.replaceAll('_', ' ').toLowerCase().replace(/^./, (c) => c.toUpperCase()) : '')

/** Facts for any title, looked up once and kept for the session, so every card can show them. */
export function mediaTip(id: number): () => Promise<Tip | null> {
  return async () => {
    const k = String(id)
    if (!cache.has(k)) remember(k, api.mediaTipData(id))
    let d: api.MediaDetail
    try { d = await cache.get(k)! } catch { cache.delete(k); return null }
    const unit = d.kind === 'manga' ? 'chapters' : 'episodes'
    const total = d.kind === 'manga' ? d.chapters : d.episodes
    const out = d.next_airing ? d.next_airing.episode - 1 : 0
    const facts: [string, string][] = []
    if (d.status) facts.push(['Status', d.status === 'RELEASING' && d.kind === 'anime' && out ? `Airing · ${out}${total ? ` of ${total}` : ''} out` : nice(d.status)])
    if (d.next_airing) facts.push(['Next episode', `Ep ${d.next_airing.episode} ${countdown(d.next_airing.at)}`])
    if (d.format) facts.push(['Format', nice(d.format)])
    if (total) facts.push([nice(unit), `${total}${d.duration && d.kind === 'anime' ? ` × ${d.duration} min` : ''}`])
    if (d.season && d.season_year) facts.push(['Season', `${nice(d.season)} ${d.season_year}`])
    if (d.studios?.[0]) facts.push(['Studio', d.studios[0]])
    if (d.score) facts.push(['AniList score', `${d.score}%`])
    const m = matches[id]?.matched
    return { title: d.title, match: m || undefined, facts, genres: d.genres.slice(0, 4), noteKind: 'synopsis', note: d.description ? plain(d.description).slice(0, 150) + (plain(d.description).length > 150 ? '…' : '') : undefined }
  }
}

/** The one hover card: a few extra facts about the card under the pointer, shown after a short pause. */
export interface Tip { title: string; facts: [string, string][]; genres?: string[]; note?: string; /** what the note is, so it can be switched off */ noteKind?: 'synopsis' | 'why'; match?: number }

const FIELD: Record<string, Fact> = { Status: 'status', 'Next episode': 'next', Starts: 'next', Format: 'format', Episodes: 'count', Chapters: 'count', Season: 'season', Studio: 'studio', 'AniList score': 'score' }
/** The card with only the facts the user left on in Settings > Cards. */
export function filterTip(t: Tip): Tip | null {
  const f = cards.facts
  const facts = t.facts.filter(([k]) => f[FIELD[k] ?? 'status'])
  const note = t.note && (t.noteKind === 'why' ? f.why : t.noteKind === 'synopsis' ? f.synopsis : true) ? t.note : undefined
  const out = { ...t, facts, genres: f.genres ? t.genres : undefined, note, match: f.match ? t.match : undefined }
  return out.facts.length || out.genres?.length || out.note || out.match ? out : null
}
export const tip = $state<{ open: boolean; x: number; y: number; w: number; h: number; data: Tip | null }>({ open: false, x: 0, y: 0, w: 0, h: 0, data: null })
let timer: number | undefined

/** A card either has its facts already, or hands over a function that fetches them when the pointer rests on it. */
export type TipSource = Tip | (() => Promise<Tip | null>)

export function showTip(el: HTMLElement, src: TipSource, delay = cards.hoverDelay) {
  clearTimeout(timer)
  if (!cards.hover) return
  timer = window.setTimeout(async () => {
    if (!el.isConnected || !el.matches(':hover, :focus-visible')) return // the card went away or the pointer left
    let data: Tip | null
    try { data = typeof src === 'function' ? await src() : src } catch { return }
    // the lookup takes a moment: only show it if the pointer is still here
    data = data && filterTip(data)
    if (!data || !el.isConnected || !el.matches(':hover, :focus-visible')) return
    const r = el.getBoundingClientRect()
    Object.assign(tip, { open: true, x: r.left, y: r.top, w: r.width, h: r.height, data })
    // the card reads the hover card's text to a screen reader while it is up
    described?.removeAttribute('aria-describedby')
    described = el
    el.setAttribute('aria-describedby', 'koma-tip')
  }, delay)
}
let described: HTMLElement | null = null
export function hideTip() {
  clearTimeout(timer)
  tip.open = false
  described?.removeAttribute('aria-describedby')
  described = null
}
