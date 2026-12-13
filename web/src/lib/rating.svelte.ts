import type { Media } from './api'

/** The show waiting for a score. Set when the last episode is done. */
// wait: the episode hasn't reached the point where the question should appear
export const rating = $state({ media: null as Media | null, wait: false })
export const askRating = (m: Media) => { rating.media = m }
export const closeRating = () => { rating.media = null }
