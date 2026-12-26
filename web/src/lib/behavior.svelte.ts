import * as api from './api'

/** Small behaviour switches that live outside the theme. */
export const behavior = $state({
  cardClick: (localStorage.getItem('koma.cardClick') === 'play' ? 'play' : 'open') as 'open' | 'play',
  swipeBack: localStorage.getItem('koma.swipeBack') !== '0',
  /** the recommendation shelves on Home */
  reco: localStorage.getItem('koma.reco') !== '0',
})
api.settingGet('swipe_back').then((v) => { if (v === '0' || v === '1') behavior.swipeBack = v === '1' }).catch(() => {})
api.settingGet('home_reco').then((v) => { if (v === '0' || v === '1') behavior.reco = v === '1' }).catch(() => {})
export function setReco(on: boolean) {
  behavior.reco = on
  localStorage.setItem('koma.reco', on ? '1' : '0')
  api.settingSet('home_reco', on ? '1' : '0').catch(() => {})
}
export function setSwipeBack(on: boolean) {
  behavior.swipeBack = on
  localStorage.setItem('koma.swipeBack', on ? '1' : '0')
  api.settingSet('swipe_back', on ? '1' : '0').catch(() => {})
}
api.settingGet('card_click').then((v) => { if (v === 'play' || v === 'open') behavior.cardClick = v }).catch(() => {})
export function setCardClick(v: 'open' | 'play') {
  behavior.cardClick = v
  localStorage.setItem('koma.cardClick', v)
  api.settingSet('card_click', v).catch(() => {})
}

/** What every card shows. All on by default; Settings > Cards turns each off. */
export const FACTS = {
  status: 'Status (airing, finished) and episodes out',
  next: 'Next episode countdown',
  format: 'Format',
  count: 'Episode or chapter count',
  season: 'Season',
  studio: 'Studio',
  score: 'AniList score',
  match: 'Match percentage',
  genres: 'Genres',
  synopsis: 'Short synopsis',
  why: 'Why it was recommended',
} as const
export type Fact = keyof typeof FACTS

export interface CardPrefs {
  badge: boolean // the Airing / Finished tag on the poster
  badgeFinished: boolean // include the tag for finished shows (off: only airing and upcoming get one)
  hover: boolean // the details card on hover
  hoverDelay: number // ms before it appears
  listMenu: boolean // add to list and copy link in the right-click menu
  facts: Record<Fact, boolean>
}
export const cardDefaults = (): CardPrefs => ({
  badge: true, badgeFinished: true, hover: true, hoverDelay: 450, listMenu: true,
  facts: Object.fromEntries(Object.keys(FACTS).map((k) => [k, true])) as Record<Fact, boolean>,
})
function sanitizeCards(r: any): CardPrefs {
  const d = cardDefaults()
  if (!r || typeof r !== 'object') return d
  const b = (v: unknown, fb: boolean) => (typeof v === 'boolean' ? v : fb)
  const facts = { ...d.facts }
  for (const k of Object.keys(facts) as Fact[]) facts[k] = b(r.facts?.[k], true)
  const delay = typeof r.hoverDelay === 'number' && Number.isFinite(r.hoverDelay) ? Math.min(2000, Math.max(0, r.hoverDelay)) : d.hoverDelay
  return { badge: b(r.badge, true), badgeFinished: b(r.badgeFinished, true), hover: b(r.hover, true), hoverDelay: delay, listMenu: b(r.listMenu, true), facts }
}
const CARDS = 'koma.cards'
function loadCards(): CardPrefs { try { return sanitizeCards(JSON.parse(localStorage.getItem(CARDS) ?? 'null')) } catch { return cardDefaults() } }
export const cards = $state<CardPrefs>(loadCards())
api.settingGet('card_prefs').then((v) => { if (v) Object.assign(cards, sanitizeCards(JSON.parse(v))) }).catch(() => {})
export function saveCards() {
  const json = JSON.stringify($state.snapshot(cards))
  localStorage.setItem(CARDS, json)
  api.settingSet('card_prefs', json).catch(() => {})
}
export function resetCards() { Object.assign(cards, cardDefaults()); saveCards() }
