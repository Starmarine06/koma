// Pure helpers for filler and recap labels. No Svelte, no DOM, so they run under `node --test`.

/** One episode's flags from Jikan, keyed by the episode number MyAnimeList uses. */
export interface EpisodeFlag { number: number; filler: boolean; recap: boolean }

export type EpisodeTag = 'Filler' | 'Recap'

/** The badge for an episode number, or null when it is canon or nothing is known about it. Filler wins over recap. */
export function tagFor(flags: EpisodeFlag[], number: number): EpisodeTag | null {
  if (!(number > 0)) return null
  const f = flags.find((x) => x.number === number)
  if (!f) return null
  if (f.filler) return 'Filler'
  if (f.recap) return 'Recap'
  return null
}

/** Episode numbers that are filler. */
export function fillerNumbers(flags: EpisodeFlag[]): Set<number> {
  return new Set(flags.filter((f) => f.filler).map((f) => f.number))
}

/**
 * Index of the next chapter to play, moving by `step` (-1 is the Next button, since the list runs newest first).
 * With `skipFiller` on, filler chapters are passed over. Returns -1 when nothing is left to play.
 * `numbers[i]` is the episode number of chapter i.
 */
export function nextUnskipped(from: number, numbers: number[], skipFiller: boolean, filler: ReadonlySet<number>, step = -1): number {
  for (let i = from + step; i >= 0 && i < numbers.length; i += step) {
    if (!skipFiller || !filler.has(numbers[i])) return i
  }
  return -1
}
