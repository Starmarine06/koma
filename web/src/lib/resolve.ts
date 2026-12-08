import * as api from './api'
import { data } from './data.svelte'
import { chapterNumber } from './util'

const STOP = new Set(['the', 'a', 'an', 'of', 'to', 'no', 'wa', 'ga', 'season', 'part', 'cour', 'tv', 'ova', 'ona', 'movie', 'sub', 'dub', 'uncut'])

export function tokens(s: string): string[] {
  return s.toLowerCase().normalize('NFKD').replace(/[\u0300-\u036f]/g, '').replace(/\(.*?\)|\[.*?\]/g, ' ').replace(/[^a-z0-9]+/g, ' ').trim().split(' ').filter((t) => t && !STOP.has(t))
}

/** 0 to 1: how alike two titles are, by shared words (Dice), with a bonus when one starts the other. */
export function similarity(a: string, b: string): number {
  const x = tokens(a), y = tokens(b)
  if (!x.length || !y.length) return 0
  const sy = new Set(y)
  const shared = x.filter((t) => sy.has(t)).length
  let s = (2 * shared) / (x.length + y.length)
  const na = x.join(' '), nb = y.join(' ')
  if (na === nb) s = 1
  else if (na.startsWith(nb) || nb.startsWith(na)) s = Math.max(s, 0.75)
  return s
}

export function bestMatch(title: string | string[], entries: api.Entry[], min = 0.6): { entry: api.Entry; score: number } | null {
  const names = Array.isArray(title) ? title : [title]
  let best: { entry: api.Entry; score: number } | null = null
  for (const e of entries) {
    const score = Math.max(...names.map((n) => similarity(n, e.title)))
    if (score >= min && (!best || score > best.score)) best = { entry: e, score }
  }
  return best
}

const withTimeout = <T,>(p: Promise<T>, ms: number): Promise<T> =>
  Promise.race([p, new Promise<T>((_, rej) => setTimeout(() => rej(new Error('timed out')), ms))])

/** Search phrasings, most specific first: the title, then without season words, then its first words. */
export function queries(title: string): string[] {
  const clean = title.replace(/\b(season|part|cour)\s*\d+\b/gi, '').replace(/\s+/g, ' ').trim()
  const words = clean.split(' ')
  return [...new Set([title.trim(), clean, words.slice(0, 3).join(' ')])].filter((q) => q.length > 1)
}

/** Installed sources of a kind in the order to try them: the preferred one first, then English and multi-language ones. */
export async function orderedSources(kind: api.Kind, exclude: string[] = []): Promise<api.Installed[]> {
  const pref = await api.settingGet('pref_source_' + kind).catch(() => null)
  const last = await api.settingGet('last_source_' + kind).catch(() => null)
  const rank = (s: api.Installed) => (s.id === pref ? 0 : s.id === last ? 1 : s.lang === 'en' ? 2 : s.lang === 'all' ? 3 : 4)
  return data.sources.filter((s) => s.kind === kind && !exclude.includes(s.id)).sort((a, b) => rank(a) - rank(b) || a.name.localeCompare(b.name))
}

export interface Resolved { source: api.Installed; entry: api.Entry; detail: api.Detail; score: number }

/** Looks for a title in one source: tries each phrasing, and only accepts a match that really lists episodes or chapters. */
export async function tryOne(s: api.Installed, title: string | string[]): Promise<Resolved | null> {
  const names = Array.isArray(title) ? title : [title]
  const qs = [...new Set(names.flatMap(queries))]
  for (const q of qs) {
    let found: api.EntryPage
    try { found = await withTimeout(api.srcSearch(s.id, q, 1), 25000) } catch { continue }
    const m = bestMatch(title, found.entries)
    if (!m) continue
    try {
      const detail = await withTimeout(api.srcDetail(s.id, m.entry.url), 30000)
      if (detail.chapters.length > 0) return { source: s, entry: m.entry, detail, score: m.score }
    } catch { /* this entry was no good; the next phrasing may find another */ }
  }
  return null
}

/** Walks the installed sources in preference order until one has the title. */
export async function resolveSource(
  kind: api.Kind, title: string | string[], opts: { exclude?: string[]; onTry?: (name: string) => void } = {},
): Promise<{ hit: Resolved | null; tried: string[] }> {
  const tried: string[] = []
  for (const s of await orderedSources(kind, opts.exclude)) {
    opts.onTry?.(s.name)
    tried.push(s.name)
    const hit = await tryOne(s, title)
    if (hit) return { hit, tried }
  }
  return { hit: null, tried }
}

/** Streams for the same episode number from some other source, when the linked one has none. */
export async function fallbackStreams(
  title: string | string[], number: number, exclude: string[], onTry?: (name: string) => void,
): Promise<{ videos: api.Video[]; source: api.Installed } | null> {
  const skip = [...exclude]
  for (;;) {
    const { hit } = await resolveSource('anime', title, { exclude: skip, onTry })
    if (!hit) return null
    skip.push(hit.source.id)
    const list = hit.detail.chapters
    const ch = list.find((c, i) => chapterNumber(c, i, list.length) === number)
    if (!ch) continue
    try {
      const videos = await withTimeout(api.srcVideos(hit.source.id, ch.url), 60000)
      if (videos.length) return { videos, source: hit.source }
    } catch { /* try the next source */ }
  }
}
