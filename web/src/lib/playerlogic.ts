// Pure helpers for the player. No Svelte, no DOM, so they can run under `node --test`.

/** Index of the entry that best matches a remembered label: exact first, then a loose contains check. */
/** What the casting server should read for the video on screen. `src` is the address the player uses. */
export function castVideo(
  src: string, converted: boolean, upstream: { url: string; headers: [string, string][] },
  bases: { local: string; trans: string; stream: string },
): { kind: 'remote' | 'file' | 'converted'; path: string; headers: [string, string][] } {
  // a conversion lives in its own folder, so everything after the route is the path
  if (converted) return { kind: 'converted', path: decodeURIComponent(src.slice(bases.trans.length)), headers: [] }
  if (src.startsWith(bases.local)) return { kind: 'file', path: decodeURIComponent(src.slice(bases.local.length)), headers: [] }
  if (src.startsWith(bases.stream)) return { kind: 'remote', path: upstream.url, headers: upstream.headers }
  return { kind: 'remote', path: src, headers: upstream.headers }
}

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

/** A name that only says which slot the track is in (ffmpeg's `audio_1`, a bare `Track 2`) is not a real name. */
function isSlotName(name: string): boolean {
  return /^audio[_ ]?\d+$/i.test(name) || /^track \d+$/i.test(name)
}

/**
 * Labels for a stream's audio tracks, in order. A real track name wins, then the language. Tracks that would
 * share a label get a number ("eng 1", "eng 2") so each one can be picked and remembered on its own.
 */
export function audioLabels(tracks: { name?: string; lang?: string }[]): string[] {
  const base = tracks.map((t, i) => {
    const name = (t.name ?? '').trim()
    const lang = (t.lang ?? '').trim()
    if (name && !isSlotName(name)) return name
    if (lang) return lang
    return `Track ${i + 1}`
  })
  const count = new Map<string, number>()
  for (const b of base) count.set(b.toLowerCase(), (count.get(b.toLowerCase()) ?? 0) + 1)
  const seen = new Map<string, number>()
  return base.map((b) => {
    const k = b.toLowerCase()
    if ((count.get(k) ?? 0) < 2) return b
    const n = (seen.get(k) ?? 0) + 1
    seen.set(k, n)
    return `${b} ${n}`
  })
}

/**
 * Index of the audio track to pick for a remembered label. A numbered label ("eng 2") only matches exactly,
 * so it never lands on a different track in the same language.
 */
export function pickAudio(labels: string[], want: string | undefined | null): number {
  const w = (want ?? '').trim().toLowerCase()
  if (!w) return -1
  const exact = labels.findIndex((l) => (l ?? '').trim().toLowerCase() === w)
  if (exact >= 0) return exact
  if (/ \d+$/.test(w)) return -1
  return matchLabel(labels, want)
}
