import type { Kind } from './api'
import type { Played } from './activity.svelte'

/** One title's AniList list entry, as the backend sends it. */
export interface RawEntry {
  status: string; progress: number; repeat?: number; score: number; updatedAt?: number
  startedAt?: { year: number | null; month: number | null; day: number | null }
  completedAt?: { year: number | null; month: number | null; day: number | null }
  media: {
    id: number; type: string; title: { romaji?: string; english?: string }; coverImage?: { large?: string }
    format?: string; episodes?: number | null; chapters?: number | null; duration?: number | null
    genres?: string[]; studios?: { nodes?: { name: string }[] }
  }
}

export interface Item { id: number; kind: Kind; title: string; cover: string | null; minutes: number; units: number; score: number }
export interface Slice { name: string; value: number; share: number }

export interface Recap {
  year: number
  hours: number; minutes: number; episodes: number; chapters: number
  titles: number; mangaTitles: number; completed: number
  topShows: Item[]; topManga: Item[]
  genres: Slice[]; studios: Slice[]
  months: number[] // minutes per month, Jan to Dec
  busiestMonth: number | null
  busiestDay: { date: string; episodes: number } | null
  favouriteWeekday: string | null
  avgScore: number | null
  topRated: Item | null
  logged: number // episodes and chapters Koma saw itself
  estimated: number // the rest, worked out from AniList dates
  persona: { name: string; line: string }
  /** Where the year began: the first show you started. */
  firstShow: { item: Item; date: string } | null
  /** Longest run of days in a row with something watched or read (only from what Koma saw). */
  streak: number | null
  /** When you watch: the hour that comes up most, as a name for the habit. Only from what Koma saw. */
  clock: { name: string; hour: number; label: string; hours: number[] } | null
  /** Your hours as feature films back to back. */
  films: number
  /** Three colours for the year, taken from your top genres. */
  aura: { genre: string; hue: number }[]
  empty: boolean
}

/** One hue per genre, so a year of genres turns into a colour. */
const GENRE_HUE: Record<string, number> = {
  Action: 25, Adventure: 85, Comedy: 70, Drama: 300, Fantasy: 280, Horror: 355, Mystery: 255, Psychological: 330, Romance: 345,
  'Sci-Fi': 205, 'Slice of Life': 145, Sports: 110, Supernatural: 265, Thriller: 12, Music: 315, Mecha: 225, Ecchi: 335, 'Mahou Shoujo': 320,
}
const hueOf = (g: string) => GENRE_HUE[g] ?? ([...g].reduce((a, c) => a + c.charCodeAt(0), 0) * 37) % 360

export type SlideId = 'intro' | 'hours' | 'fun' | 'top' | 'list' | 'genres' | 'aura' | 'months' | 'clock' | 'streak' | 'day' | 'first' | 'studio' | 'manga' | 'persona' | 'share'
/** The slides worth showing for this recap, in order. The tone picks the page's spot colour. */
export function slideList(r: Recap): { id: SlideId; tone: number }[] {
  if (r.empty) return []
  const s: { id: SlideId; tone: number }[] = [{ id: 'intro', tone: 0 }, { id: 'hours', tone: 1 }]
  if (r.films >= 2) s.push({ id: 'fun', tone: 2 })
  if (r.topShows.length) s.push({ id: 'top', tone: 2 }, { id: 'list', tone: 0 })
  if (r.genres.length) s.push({ id: 'genres', tone: 1 })
  if (r.aura.length) s.push({ id: 'aura', tone: 2 })
  if (r.busiestMonth !== null) s.push({ id: 'months', tone: 0 })
  if (r.clock) s.push({ id: 'clock', tone: 1 })
  if (r.streak) s.push({ id: 'streak', tone: 2 })
  if (r.busiestDay) s.push({ id: 'day', tone: 0 })
  if (r.firstShow) s.push({ id: 'first', tone: 1 })
  if (r.studios.length) s.push({ id: 'studio', tone: 2 })
  if (r.chapters > 0) s.push({ id: 'manga', tone: 0 })
  s.push({ id: 'persona', tone: 1 }, { id: 'share', tone: 2 })
  return s
}

const MONTHS = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December']
const WEEKDAYS = ['Sunday', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday']
export const monthName = (i: number) => MONTHS[i]

const nameOf = (m: RawEntry['media']) => m.title.english || m.title.romaji || 'Untitled'
const when = (d?: { year: number | null; month: number | null; day: number | null }) =>
  d && d.year ? new Date(d.year, (d.month ?? 7) - 1, d.day ?? 15, 12).getTime() : null

/** Years that have anything in them, newest first. */
export function yearsWith(entries: RawEntry[], log: Played[]): number[] {
  const ys = new Set<number>()
  for (const e of entries) {
    if (e.completedAt?.year) ys.add(e.completedAt.year)
    if (e.startedAt?.year && e.progress > 0) ys.add(e.startedAt.year)
  }
  for (const p of log) ys.add(new Date(p.at).getFullYear())
  return [...ys].sort((a, b) => b - a)
}

interface Ev { id: number; kind: Kind; title: string; cover: string | null; genres: string[]; studio: string | null; minutes: number; units: number; at: number; logged: boolean; from?: number }

export function buildRecap(year: number, entries: RawEntry[], log: Played[]): Recap {
  const byKey = new Map<string, RawEntry>()
  for (const e of entries) byKey.set(`${e.media.type === 'MANGA' ? 'manga' : 'anime'}${e.media.id}`, e)
  const evs: Ev[] = []
  const covered = new Set<string>()

  // what Koma saw happen, episode by episode
  for (const p of log) {
    if (new Date(p.at).getFullYear() !== year) continue
    const key = `${p.kind}${p.id}`
    covered.add(key)
    const raw = byKey.get(key)
    evs.push({
      id: p.id, kind: p.kind, title: p.title, cover: p.cover, genres: raw?.media.genres ?? [], studio: raw?.media.studios?.nodes?.[0]?.name ?? null,
      minutes: p.kind === 'anime' ? p.minutes || raw?.media.duration || 24 : 0, units: 1, at: p.at, logged: true,
    })
  }
  // everything else: AniList only knows the dates a title was started and finished, so those titles count in one go
  for (const e of entries) {
    const kind: Kind = e.media.type === 'MANGA' ? 'manga' : 'anime'
    if (covered.has(`${kind}${e.media.id}`)) continue
    const done = when(e.completedAt)
    const start = when(e.startedAt)
    let at: number | null = null
    let from: number | undefined
    if (done && new Date(done).getFullYear() === year) { at = done; if (start && start < done) from = start }
    else if (start && new Date(start).getFullYear() === year && e.progress > 0 && !(done && new Date(done).getFullYear() !== year)) at = start
    if (at === null) continue
    const units = e.progress || (e.status === 'COMPLETED' ? (kind === 'anime' ? e.media.episodes : e.media.chapters) ?? 0 : 0)
    if (!units) continue
    evs.push({
      id: e.media.id, kind, title: nameOf(e.media), cover: e.media.coverImage?.large ?? null, genres: e.media.genres ?? [],
      studio: e.media.studios?.nodes?.[0]?.name ?? null, minutes: kind === 'anime' ? units * (e.media.duration || 24) : 0, units, at, logged: false, from,
    })
  }

  const anime = evs.filter((e) => e.kind === 'anime')
  const manga = evs.filter((e) => e.kind === 'manga')
  const minutes = anime.reduce((a, e) => a + e.minutes, 0)
  const episodes = anime.reduce((a, e) => a + e.units, 0)
  const chapters = manga.reduce((a, e) => a + e.units, 0)

  const perTitle = (list: Ev[]): Item[] => {
    const m = new Map<number, Item>()
    for (const e of list) {
      const cur = m.get(e.id) ?? { id: e.id, kind: e.kind, title: e.title, cover: e.cover, minutes: 0, units: 0, score: byKey.get(`${e.kind}${e.id}`)?.score ?? 0 }
      cur.minutes += e.minutes
      cur.units += e.units
      m.set(e.id, cur)
    }
    return [...m.values()]
  }
  const shows = perTitle(anime)
  const mangas = perTitle(manga)
  const topShows = [...shows].sort((a, b) => b.minutes - a.minutes).slice(0, 5)
  const topManga = [...mangas].sort((a, b) => b.units - a.units).slice(0, 5)

  const slices = (pick: (e: Ev) => string[]): Slice[] => {
    const m = new Map<string, number>()
    for (const e of anime) for (const g of pick(e)) m.set(g, (m.get(g) ?? 0) + e.minutes / Math.max(1, pick(e).length))
    const total = [...m.values()].reduce((a, b) => a + b, 0) || 1
    return [...m.entries()].sort((a, b) => b[1] - a[1]).slice(0, 5).map(([name, value]) => ({ name, value, share: value / total }))
  }
  const genres = slices((e) => e.genres)
  const studios = slices((e) => (e.studio ? [e.studio] : []))

  const months = Array(12).fill(0) as number[]
  for (const e of evs) {
    const weight = e.kind === 'anime' ? e.minutes : e.units * 4
    // a title finished in one year but started earlier is spread over the months it was in progress
    const first = e.from && new Date(e.from).getFullYear() === year ? new Date(e.from).getMonth() : e.from ? 0 : new Date(e.at).getMonth()
    const last = new Date(e.at).getMonth()
    for (let m = first; m <= last; m++) months[m] += weight / (last - first + 1)
  }
  const peak = Math.max(...months)
  const busiestMonth = peak > 0 ? months.indexOf(peak) : null

  // day-level facts need real timestamps, so they come from what Koma saw
  const real = evs.filter((e) => e.logged && e.kind === 'anime')
  const days = new Map<string, number>()
  const weekdays = Array(7).fill(0) as number[]
  for (const e of real) {
    const d = new Date(e.at)
    const k = d.toLocaleDateString(undefined, { month: 'long', day: 'numeric' })
    days.set(k, (days.get(k) ?? 0) + e.units)
    weekdays[d.getDay()] += e.minutes
  }
  const bestDay = [...days.entries()].sort((a, b) => b[1] - a[1])[0]
  const wdPeak = Math.max(...weekdays)

  const finished = entries.filter((e) => e.media.type !== 'MANGA' && e.status === 'COMPLETED' && e.completedAt?.year === year)
  const scored = finished.filter((e) => e.score > 0)
  const avgScore = scored.length ? Math.round((scored.reduce((a, e) => a + e.score, 0) / scored.length) / 10 * 10) / 10 : null
  const best = [...scored].sort((a, b) => b.score - a.score)[0]
  const topRated = best ? { id: best.media.id, kind: 'anime' as Kind, title: nameOf(best.media), cover: best.media.coverImage?.large ?? null, minutes: 0, units: best.progress, score: best.score } : null

  // when and how often, from what Koma saw happen
  const seenAll = evs.filter((e) => e.logged)
  const hourBins = Array(24).fill(0) as number[]
  for (const e of seenAll) hourBins[new Date(e.at).getHours()] += e.units
  const seenTotal = hourBins.reduce((a, b) => a + b, 0)
  const peakHour = hourBins.indexOf(Math.max(...hourBins))
  const clock = seenTotal >= 6 ? {
    name: peakHour >= 22 || peakHour <= 4 ? 'Night Owl' : peakHour <= 8 ? 'Early Bird' : peakHour <= 16 ? 'Daytime Watcher' : 'Prime-Time Regular',
    hour: peakHour, label: `${peakHour % 12 === 0 ? 12 : peakHour % 12} ${peakHour < 12 ? 'AM' : 'PM'}`, hours: hourBins,
  } : null
  const dayKeys = [...new Set(seenAll.map((e) => { const d = new Date(e.at); return Math.floor(new Date(d.getFullYear(), d.getMonth(), d.getDate(), 12).getTime() / 86_400_000) }))].sort((a, b) => a - b)
  let longest = dayKeys.length ? 1 : 0, run = 1
  for (let i = 1; i < dayKeys.length; i++) { run = dayKeys[i] === dayKeys[i - 1] + 1 ? run + 1 : 1; longest = Math.max(longest, run) }

  const firstEv = [...anime].sort((a, b) => (a.from ?? a.at) - (b.from ?? b.at))[0]
  const firstShow = firstEv
    ? { item: { id: firstEv.id, kind: firstEv.kind, title: firstEv.title, cover: firstEv.cover, minutes: 0, units: 0, score: 0 }, date: new Date(firstEv.from ?? firstEv.at).toLocaleDateString(undefined, { month: 'long', day: 'numeric' }) }
    : null

  const loggedCount = evs.filter((e) => e.logged).reduce((a, e) => a + e.units, 0)
  const total = episodes + chapters
  const hours = Math.round(minutes / 6) / 10

  return {
    year, hours, minutes, episodes, chapters, titles: shows.length, mangaTitles: mangas.length, completed: finished.length,
    topShows, topManga, genres, studios, months, busiestMonth,
    busiestDay: bestDay ? { date: bestDay[0], episodes: bestDay[1] } : null,
    favouriteWeekday: wdPeak > 0 ? WEEKDAYS[weekdays.indexOf(wdPeak)] : null,
    avgScore, topRated, logged: loggedCount, estimated: Math.max(0, total - loggedCount),
    persona: persona(hours, shows.length, genres[0]?.name, finished.length),
    firstShow, streak: longest >= 2 ? longest : null, clock,
    films: Math.round(minutes / 110),
    aura: genres.slice(0, 3).map((g) => ({ genre: g.name, hue: hueOf(g.name) })),
    empty: total === 0,
  }
}

function persona(hours: number, titles: number, genre: string | undefined, finished: number): { name: string; line: string } {
  if (hours >= 400) return { name: 'The Marathoner', line: 'Sleep is a side quest.' }
  if (titles >= 60) return { name: 'The Taste Tester', line: 'You sampled half the season and kept the good stuff.' }
  const byGenre: Record<string, { name: string; line: string }> = {
    Romance: { name: 'The Hopeless Romantic', line: 'Every confession scene hit you personally.' },
    Action: { name: 'The Adrenaline Seeker', line: 'If it didn’t explode, you skipped it.' },
    Comedy: { name: 'The Comfort Watcher', line: 'You came for the laughs and stayed for the chaos.' },
    Horror: { name: 'The Night Owl', line: 'Lights off, volume up.' },
    Fantasy: { name: 'The World Hopper', line: 'You lived in six other worlds this year.' },
    'Slice of Life': { name: 'The Quiet One', line: 'Tea, rain and a slow episode. Perfect.' },
    'Sci-Fi': { name: 'The Future Gazer', line: 'You asked the big questions and watched anyway.' },
    Psychological: { name: 'The Overthinker', line: 'You rewatched that ending four times.' },
    Sports: { name: 'The Hype Machine', line: 'You yelled at a screen and meant it.' },
  }
  if (genre && byGenre[genre]) return byGenre[genre]
  if (finished >= 15) return { name: 'The Finisher', line: 'You don’t leave a show hanging.' }
  return { name: 'The Casual Fan', line: 'No rush, no guilt, just good episodes.' }
}
