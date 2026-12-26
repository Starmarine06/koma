// Pure helpers for the player. No Svelte, no DOM, so they can run under `node --test`.

/** Index of the entry that best matches a remembered label: exact first, then a loose contains check. */
export function matchLabel(labels: string[], want: string | undefined | null): number {
  const w = (want ?? '').trim().toLowerCase()
  if (!w) return -1
  const norm = labels.map((l) => (l ?? '').trim().toLowerCase())
  const exact = norm.indexOf(w)
  if (exact >= 0) return exact
  return norm.findIndex((x) => x.length > 0 && (x.includes(w) || w.includes(x)))
}

/** Volume after a step, kept within 0..1 and rounded so 0.1 + 0.05 never shows as 0.1500000001. */
export function stepVolume(volume: number, delta: number): number {
  const v = Math.min(1, Math.max(0, volume + delta))
  return Math.round(v * 100) / 100
}

/** One tick of the "Next episode in N" countdown. `fire` means start the next episode now. */
export function countdownStep(n: number | null): { next: number | null; fire: boolean } {
  if (n === null) return { next: null, fire: false }
  if (n <= 1) return { next: null, fire: true }
  return { next: n - 1, fire: false }
}

/** Whether a stalled direct file should be reconnected from where it stopped. */
export function shouldReconnect(stalledMs: number, retries: number, paused: boolean): boolean {
  return !paused && stalledMs >= STALL_MS && retries < MAX_STALL_RETRIES
}
export const STALL_MS = 12000
export const MAX_STALL_RETRIES = 3

/** Key for the per-show memory. Shows without an AniList id fall back to their title. */
export function showKey(id: number | undefined | null, title: string): string {
  return id ? String(id) : title
}
