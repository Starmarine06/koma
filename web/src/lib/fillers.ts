// Filler and recap flags for an anime, loaded once per MyAnimeList id for the session. The Rust side keeps
// the copy in the store, so this only saves the round trip. Any failure gives an empty list: no labels.
import { animeFillers } from './api'
import type { EpisodeFlag } from './fillerlogic'

const memo = new Map<number, Promise<EpisodeFlag[]>>()

export function loadFillers(malId: number | null | undefined): Promise<EpisodeFlag[]> {
  if (!malId || malId <= 0) return Promise.resolve([])
  let p = memo.get(malId)
  if (!p) {
    // an empty answer (offline, or nothing listed yet) is not remembered, so the next open asks again
    p = animeFillers(malId)
      .then((r) => { if (!r.length) memo.delete(malId); return r })
      .catch(() => { memo.delete(malId); return [] as EpisodeFlag[] })
    memo.set(malId, p)
  }
  return p
}
