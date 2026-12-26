export type PageId = 'home' | 'library' | 'browse' | 'discover' | 'chart' | 'films' | 'downloads' | 'recap' | 'settings'
export type Kind = 'anime' | 'manga'

export type Route =
  | { page: PageId }
  | { page: PageId; media: { id: number; kind: Kind } }
  | { page: PageId; person: { kind: 'staff' | 'character' | 'studio'; id: number; name: string } }
  | { page: PageId; film: { imdb: string; kind: 'movie' | 'series' } }
  | { page: PageId; source: { id: string; url: string; title: string; kind: Kind; image?: string | null } }

export const pages: { id: PageId; label: string; icon: string }[] = [
  { id: 'home', label: 'Home', icon: 'home' },
  { id: 'library', label: 'Library', icon: 'library' },
  { id: 'browse', label: 'Browse', icon: 'browse' },
  { id: 'discover', label: 'Discover', icon: 'discover' },
  { id: 'chart', label: 'Chart', icon: 'chart' },
  { id: 'films', label: 'Films', icon: 'films' },
  { id: 'downloads', label: 'Downloads', icon: 'downloads' },
  { id: 'recap', label: 'Recap', icon: 'star' },
  { id: 'settings', label: 'Settings', icon: 'settings' },
]

export const nav = $state({
  stack: [{ page: 'home' }] as Route[],
  forward: [] as Route[],
  /** Ask Browse to focus its search box on arrival. */
  focusSearch: 0,
})

export const current = () => nav.stack[nav.stack.length - 1]

export function go(page: PageId) {
  if (current().page === page && nav.stack.length === 1) return
  nav.stack = [{ page }]
  nav.forward = []
}

export function push(r: Route) {
  nav.stack.push(r)
  nav.forward = []
}

export function back() {
  if (nav.stack.length > 1) nav.forward.push(nav.stack.pop()!)
}

export function ahead() {
  const r = nav.forward.pop()
  if (r) nav.stack.push(r)
}

export const canBack = () => nav.stack.length > 1
export const canAhead = () => nav.forward.length > 0

export function openMedia(id: number, kind: Kind) {
  push({ page: current().page, media: { id, kind } })
}

export function openPerson(kind: 'staff' | 'character' | 'studio', id: number, name: string) {
  push({ page: current().page, person: { kind, id, name } })
}

export function openFilm(imdb: string, kind: 'movie' | 'series') {
  push({ page: current().page, film: { imdb, kind } })
}

export function openSource(s: { id: string; url: string; title: string; kind: Kind; image?: string | null }) {
  push({ page: current().page, source: s })
}

/** Opens Browse's search without throwing away where you were: Back still returns to it. */
export function search() {
  const c = current()
  if (c.page !== 'browse' || Object.keys(c).length > 1) push({ page: 'browse' })
  nav.focusSearch++
}
