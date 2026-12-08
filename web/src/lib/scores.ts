/** AniList scoring systems. Scores travel as 0 to 100 and are shown the way the account is set up. */
export type ScoreFormat = 'POINT_100' | 'POINT_10_DECIMAL' | 'POINT_10' | 'POINT_5' | 'POINT_3'

export const FACES = ['🙁', '😐', '🙂']
const FACE_RAW = [35, 60, 85] // what AniList stores for each smiley

export const asFormat = (f: string | undefined | null): ScoreFormat =>
  f === 'POINT_100' || f === 'POINT_10_DECIMAL' || f === 'POINT_5' || f === 'POINT_3' ? f : 'POINT_10'

/** The score as the account shows it, as text. Empty when unscored. */
export function scoreText(raw: number, f: ScoreFormat): string {
  if (!raw) return ''
  switch (f) {
    case 'POINT_100': return `${raw}/100`
    case 'POINT_10_DECIMAL': return `${(raw / 10).toFixed(1)}/10`
    case 'POINT_5': return `${Math.max(1, Math.round(raw / 20))}/5`
    case 'POINT_3': return FACES[raw <= 35 ? 0 : raw <= 60 ? 1 : 2]
    default: return `${Math.max(1, Math.round(raw / 10))}/10`
  }
}

/** A choice in the account's own scale to the 0 to 100 value AniList stores. */
export const toRaw = (n: number, f: ScoreFormat): number => {
  switch (f) {
    case 'POINT_100': return Math.round(n)
    case 'POINT_10_DECIMAL': return Math.round(n * 10)
    case 'POINT_5': return Math.round(n * 20)
    case 'POINT_3': return FACE_RAW[Math.min(3, Math.max(1, Math.round(n))) - 1]
    default: return Math.round(n * 10)
  }
}

/** The stored 0 to 100 value as a choice in the account's own scale (1 to 10, 1 to 5, 1 to 3). */
export const fromRaw = (raw: number, f: ScoreFormat): number => {
  if (!raw) return 0
  switch (f) {
    case 'POINT_5': return Math.max(1, Math.round(raw / 20))
    case 'POINT_3': return raw <= 35 ? 1 : raw <= 60 ? 2 : 3
    default: return Math.max(1, Math.round(raw / 10))
  }
}
