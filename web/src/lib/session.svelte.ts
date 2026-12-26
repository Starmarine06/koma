import * as api from './api'
import { finish } from './history.svelte'
import { toast } from './toast.svelte'
import { askRating } from './rating.svelte'
import { LIST_NOT_READY, progressWrite, retryDelay } from './listgate'

export const session = $state({
  user: null as api.Viewer | null,
  lists: [] as api.ListEntry[],
  busy: false,
  error: '',
  ready: false,
  /** True only once the AniList lists have actually loaded. Nothing is written to the list before that. */
  listsReady: false,
})

let retryTimer: ReturnType<typeof setTimeout> | null = null
let attempt = 0

/** Loads both lists. On failure the lists stay unready and a retry is scheduled, so writes stay blocked until they load. */
function loadLists(): Promise<boolean> {
  if (!session.user) return Promise.resolve(false)
  const id = session.user.id
  // one load per account at a time, so an older answer can't arrive after a newer one and replace it
  if (loading?.id !== id) {
    const run = fetchLists(id).finally(() => { if (loading?.run === run) loading = null })
    loading = { id, run }
  }
  return loading.run
}
let loading: { id: number; run: Promise<boolean> } | null = null

async function fetchLists(id: number): Promise<boolean> {
  try {
    const [a, m] = await Promise.all([api.myLists(id, 'anime'), api.myLists(id, 'manga')])
    if (session.user?.id !== id) return false // signed out or switched accounts meanwhile
    session.lists = [...a, ...m]
    session.listsReady = true
    attempt = 0
    // AniList is back: replace the stand-in account with the real name, picture and score format
    if (session.user.partial) api.sessionCheck().then((u) => { if (u && session.user) session.user = u }).catch(() => {})
    if (retryTimer) { clearTimeout(retryTimer); retryTimer = null }
    return true
  } catch {
    session.listsReady = false
    scheduleRetry()
    return false
  }
}

function scheduleRetry() {
  if (retryTimer || !session.user) return
  retryTimer = setTimeout(() => {
    retryTimer = null
    loadLists()
  }, retryDelay(attempt))
  attempt++
}

/** Tries to load the lists now if they aren't ready, and reports whether they are. */
async function listsReadyNow(): Promise<boolean> {
  if (!session.listsReady && session.user) await loadLists()
  return session.listsReady
}

async function requireLists() {
  if (!(await listsReadyNow())) throw new Error(LIST_NOT_READY)
}

export async function restore() {
  try {
    session.user = await api.sessionCheck()
    await loadLists()
  } catch (e) {
    session.error = String(e)
  } finally {
    session.ready = true
  }
}

export async function signIn() {
  session.busy = true
  session.error = ''
  try {
    session.user = await api.login()
    await loadLists()
  } catch (e) {
    session.error = String(e)
  } finally {
    session.busy = false
  }
}

export async function signOut() {
  await api.logout()
  session.user = null
  session.lists = []
  session.listsReady = false
  loading = null
  if (retryTimer) { clearTimeout(retryTimer); retryTimer = null }
  attempt = 0
}

export function entryFor(mediaId: number, kind: api.Kind) {
  return session.lists.find((e) => e.media.id === mediaId && e.media.kind === kind)
}

/**
 * Update progress locally and on AniList, then reflect it in the cached lists.
 * Returns false, writing nothing, when the progress would go down, unless the viewer asked for that
 * by hand (`byHand`). Throws when the list isn't loaded yet.
 */
export async function setProgress(m: api.Media, number: number, total: number | null, byHand = false): Promise<boolean> {
  await listsReadyNow()
  const current = entryFor(m.id, m.kind)?.progress
  const gate = progressWrite(current, number, session.listsReady)
  if (gate === 'not-ready') throw new Error(LIST_NOT_READY)
  if (gate === 'lower' && !byHand) return false
  const done = total !== null && number >= total
  const status = done ? 'COMPLETED' : 'CURRENT'
  await api.syncProgress(m.id, number, status)
  const had = entryFor(m.id, m.kind)
  if (done) {
    finish(m.kind, m.id, number)
    toast(`${m.title} completed`, 'ok')
    if (session.user && !had?.score) askRating(m)
  }
  const e = entryFor(m.id, m.kind)
  if (e) {
    e.progress = number
    e.status = status
    e.updated = Math.floor(Date.now() / 1000)
  } else if (session.user) {
    session.lists.push({ media: m, status, progress: number, total, updated: Math.floor(Date.now() / 1000) })
  }
  return true
}

/** Puts a title on your AniList list (plan to watch, or watching) without touching progress it already has. */
export async function addToList(m: api.Media, status: 'PLANNING' | 'CURRENT') {
  if (!session.user) { toast('Sign in to AniList to use your list.', 'info', 3500); return false }
  const wasReady = session.listsReady
  await requireLists()
  const had = entryFor(m.id, m.kind)
  // the button was offered before we knew what was on the list, so don't move something already there
  if (!wasReady && had) { toast(`${m.title} is already on your list`, 'info', 3000); return false }
  const progress = had?.progress ?? 0
  await api.syncProgress(m.id, progress, status)
  if (had) had.status = status
  else session.lists.push({ media: m, status, progress: 0, total: null, updated: Math.floor(Date.now() / 1000) })
  toast(`${m.title} added to ${status === 'PLANNING' ? 'plan to watch' : 'watching'}`, 'ok', 2500)
  return true
}

/** Sets status and progress together (the "Edit list" dialog) on AniList and in the cached lists. */
export async function saveEntry(m: api.Media, status: string, progress: number, total: number | null) {
  await requireLists()
  await api.syncProgress(m.id, progress, status)
  const e = entryFor(m.id, m.kind)
  const updated = Math.floor(Date.now() / 1000)
  if (e) { e.status = status; e.progress = progress; e.updated = updated }
  else session.lists.push({ media: m, status, progress, total, updated })
}

/** Save your score (0 to 100, 0 clears it) on AniList and in the cached lists. */
export async function rate(m: api.Media, score: number) {
  await requireLists()
  await api.rateMedia(m.id, score)
  const e = entryFor(m.id, m.kind)
  if (e) e.score = score
}
