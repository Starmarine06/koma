import type { Media } from './api'

/** The show waiting for a score. Set when the last episode is done. */
export const rating = $state<{ media: Media | null }>({ media: null })
export const askRating = (m: Media) => { rating.media = m }
export const closeRating = () => { rating.media = null }
