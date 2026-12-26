import * as api from './api'

/** Recommendation shelves the user hid, and genres they want left out of suggestions. */
export interface HiddenShelf { id: string; title: string }
export const recoPrefs = $state({ shelves: [] as HiddenShelf[], genres: [] as string[] })

const LS = 'koma.recoprefs'

function cleanShelves(a: unknown): HiddenShelf[] {
  if (!Array.isArray(a)) return []
  return a
    .filter((x): x is HiddenShelf => !!x && typeof x.id === 'string' && typeof x.title === 'string')
    .slice(0, 100)
}
function cleanGenres(a: unknown): string[] {
  if (!Array.isArray(a)) return []
  return a.filter((x): x is string => typeof x === 'string').slice(0, 200)
}
function apply(o: any) {
  recoPrefs.shelves = cleanShelves(o?.shelves)
  recoPrefs.genres = cleanGenres(o?.genres)
}

try { const raw = localStorage.getItem(LS); if (raw) apply(JSON.parse(raw)) } catch { /* defaults */ }
api.settingGet('reco_prefs').then((v) => {
  if (!v) return
  try { apply(JSON.parse(v)); localStorage.setItem(LS, v) } catch { /* ignore a bad value */ }
}).catch(() => {})

function persist() {
  const json = JSON.stringify({ shelves: recoPrefs.shelves, genres: recoPrefs.genres })
  localStorage.setItem(LS, json)
  api.settingSet('reco_prefs', json).catch(() => {})
}

export function hideShelf(id: string, title: string) {
  if (recoPrefs.shelves.some((s) => s.id === id)) return
  recoPrefs.shelves = [...recoPrefs.shelves, { id, title }]
  persist()
}
export function showShelf(id: string) {
  recoPrefs.shelves = recoPrefs.shelves.filter((s) => s.id !== id)
  persist()
}
export function muteGenre(genre: string) {
  const g = genre.trim()
  if (!g || isMutedGenre([g])) return
  recoPrefs.genres = [...recoPrefs.genres, g]
  persist()
}
export function unmuteGenre(genre: string) {
  const k = genre.toLowerCase()
  recoPrefs.genres = recoPrefs.genres.filter((g) => g.toLowerCase() !== k)
  persist()
}
/** True when any of these genres is muted. Case does not matter. */
export function isMutedGenre(genres: readonly string[]): boolean {
  if (!recoPrefs.genres.length) return false
  const muted = new Set(recoPrefs.genres.map((g) => g.toLowerCase()))
  return genres.some((g) => muted.has(g.toLowerCase()))
}
