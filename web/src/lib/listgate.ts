// Rules for writing to the AniList list. Kept free of imports so they can be tested on their own.

export const LIST_NOT_READY =
  "Your AniList list hasn't loaded yet, so nothing was saved. We'll keep trying in the background. Give it a moment and try again."

/** What to do with a progress write. A write is blocked until the list has loaded, and never lowers progress. */
export type ProgressWrite = 'write' | 'not-ready' | 'lower'

export function progressWrite(current: number | undefined, next: number, listReady: boolean): ProgressWrite {
  if (!listReady) return 'not-ready'
  if (current !== undefined && next < current) return 'lower'
  return 'write'
}

/** Delay before the next try to load the list: 5s, 10s, 20s ... capped at 2 minutes. */
export function retryDelay(attempt: number): number {
  return Math.min(120_000, 5_000 * 2 ** Math.max(0, attempt))
}
