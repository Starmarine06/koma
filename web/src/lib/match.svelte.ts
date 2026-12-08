import * as api from './api'
import { session } from './session.svelte'

/** Match percentages by AniList id. 0 means "couldn't be worked out", so nothing is shown for it. */
export const matches = $state<Record<number, api.Match>>({})
const pending = new Set<number>()

export async function loadMatches(ids: number[]) {
  const user = session.user
  if (!user) return
  const need = [...new Set(ids)].filter((i) => !(i in matches) && !pending.has(i))
  if (!need.length) return
  need.forEach((i) => pending.add(i))
  try {
    for (let i = 0; i < need.length; i += 50) {
      const chunk = need.slice(i, i + 50)
      const got = await api.matchFor(user.id, chunk)
      for (const m of got) matches[m.id] = m
      for (const id of chunk) if (!(id in matches)) matches[id] = { id, matched: 0, traits: [], because: [] }
    }
  } catch { /* the percentage is a bonus; stay quiet and try again next time */ }
  finally { need.forEach((i) => pending.delete(i)) }
}

export const matchTitle = (m: api.Match | undefined) =>
  m && m.matched ? ['Based on your AniList history', m.traits.length ? 'Lines up with: ' + m.traits.join(', ') : '', m.because.length ? 'Like: ' + m.because.join(', ') : ''].filter(Boolean).join('\n') : ''
