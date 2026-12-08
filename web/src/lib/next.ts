import { lastFor } from './history.svelte'
import type { Kind } from './api'

/** Which chapter "Continue" should open: what was last played here (if it's ahead of the tracker), else the one after what's finished. */
export function nextIndex(chapters: unknown[], nums: number[], progress: number, mediaId: number | null, kind: Kind): number {
  if (chapters.length === 0) return -1
  if (mediaId === null) return chapters.length - 1
  const last = lastFor(kind, mediaId)
  if (last?.number && last.number > progress) {
    const at = nums.findIndex((n) => n === last.number)
    if (at >= 0) {
      if (last.fraction < 0.97) return at
      const nxt = nums.findIndex((n) => n === (last.number ?? 0) + 1)
      if (nxt >= 0) return nxt
    }
  }
  let best = -1
  chapters.forEach((_, i) => { if (nums[i] === progress + 1) best = i })
  if (best >= 0) return best
  const later = chapters.map((_, i) => i).filter((i) => nums[i] > progress)
  return later.length ? later[later.length - 1] : 0
}
