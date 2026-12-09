import * as api from './api'
import { finish } from './history.svelte'
import { toast } from './toast.svelte'
import { askRating } from './rating.svelte'

export const session = $state({
  user: null as api.Viewer | null,
  lists: [] as api.ListEntry[],
  busy: false,
  error: '',
  ready: false,
})

async function loadLists() {
  if (!session.user) return
  const id = session.user.id
  const [a, m] = await Promise.all([api.myLists(id, 'anime'), api.myLists(id, 'manga')])
  session.lists = [...a, ...m]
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
}

export function entryFor(mediaId: number, kind: api.Kind) {
  return session.lists.find((e) => e.media.id === mediaId && e.media.kind === kind)
}

/** Update progress locally and on AniList, then reflect it in the cached lists. */
export async function setProgress(m: api.Media, number: number, total: number | null) {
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
}

/** Puts a title on your AniList list (plan to watch, or watching) without touching progress it already has. */
export async function addToList(m: api.Media, status: 'PLANNING' | 'CURRENT') {
  if (!session.user) { toast('Sign in to AniList to use your list.', 'info', 3500); return false }
  const had = entryFor(m.id, m.kind)
  const progress = had?.progress ?? 0
  await api.syncProgress(m.id, progress, status)
  if (had) had.status = status
  else session.lists.push({ media: m, status, progress: 0, total: null, updated: Math.floor(Date.now() / 1000) })
  toast(`${m.title} added to ${status === 'PLANNING' ? 'plan to watch' : 'watching'}`, 'ok', 2500)
  return true
}

/** Sets status and progress together (the "Edit list" dialog) on AniList and in the cached lists. */
export async function saveEntry(m: api.Media, status: string, progress: number, total: number | null) {
  await api.syncProgress(m.id, progress, status)
  const e = entryFor(m.id, m.kind)
  const updated = Math.floor(Date.now() / 1000)
  if (e) { e.status = status; e.progress = progress; e.updated = updated }
  else session.lists.push({ media: m, status, progress, total, updated })
}

/** Save your score (0 to 100, 0 clears it) on AniList and in the cached lists. */
export async function rate(m: api.Media, score: number) {
  await api.rateMedia(m.id, score)
  const e = entryFor(m.id, m.kind)
  if (e) e.score = score
}
