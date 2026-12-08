import * as api from './api'
import { toast } from './toast.svelte'
import { errText } from './util'

/** Titles you are waiting on, and what Koma has told you about them. */
export const watch = $state({ rows: [] as api.WatchRow[], notes: [] as api.Note[], busy: new Set<string>() })

const key = (id: number, kind: api.Kind) => `${kind}:${id}`

export async function refreshWatch() {
  try {
    const [rows, notes] = await Promise.all([api.watchList(), api.notesList()])
    watch.rows = rows
    watch.notes = notes
  } catch { /* keep what we had */ }
}

export const watching = (id: number, kind: api.Kind) => watch.rows.find((r) => r.media_id === id && r.kind === kind)
export const unseen = () => watch.notes.filter((n) => !n.seen).length

export async function toggleWatch(m: { id: number; kind: api.Kind; title: string; cover: string | null }, mode: 'finished' | 'episodes' = 'finished') {
  const k = key(m.id, m.kind)
  if (watch.busy.has(k)) return
  watch.busy.add(k)
  try {
    if (watching(m.id, m.kind)) {
      await api.watchRemove(m.id, m.kind)
      toast(`Won’t notify you about ${m.title}`)
    } else {
      const row = await api.watchAdd({ media_id: m.id, kind: m.kind, title: m.title, cover: m.cover }, mode)
      toast(row.done ? `${m.title} is already fully released` : mode === 'episodes' ? `You’ll hear about each new episode of ${m.title}` : `You’ll be told when ${m.title} is fully out`, 'ok')
    }
    await refreshWatch()
  } catch (e) {
    toast(errText(e), 'error')
  } finally {
    watch.busy.delete(k)
  }
}

export async function setMode(r: api.WatchRow, mode: 'finished' | 'episodes') {
  try {
    await api.watchAdd({ media_id: r.media_id, kind: r.kind, title: r.title, cover: r.cover }, mode)
    await refreshWatch()
  } catch (e) { toast(errText(e), 'error') }
}
