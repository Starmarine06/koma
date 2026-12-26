// Pure settings and routing for night mode (a compressor plus a gentle voice lift). No Web Audio here, so it runs under `node --test`.

/** Tuning for the dialogue chain. Kept gentle: the goal is quieter peaks and clearer speech, not a squashed mix. */
export const NIGHT = {
  threshold: -28, // dB, where compression starts
  knee: 18, // dB, soft knee so the change is not abrupt
  ratio: 4,
  attack: 0.004, // seconds
  release: 0.25, // seconds
  makeup: 1.4, // linear gain after compression, about +3 dB, to get back the level the compressor took
  voiceHz: 2600, // the band where speech is easiest to lose under music and effects
  voiceDb: 3,
  voiceQ: 0.9,
} as const

export type NightNode = 'voice' | 'comp' | 'makeup'

/** The processing nodes between the video's sound and the output, in order. Empty when night mode is off, so the sound passes straight through. */
export function nightRoute(on: boolean): NightNode[] {
  return on ? ['voice', 'comp', 'makeup'] : []
}

/**
 * Whether the browser will let the element's sound go through Web Audio. A cross-origin element without CORS
 * is silenced by the browser once it is routed, so only elements that read as same-origin or that come through
 * MediaSource (hls.js and dash.js play from blob URLs) are allowed.
 */
export function canRouteSound(crossOrigin: string | null, viaMediaSource: boolean): boolean {
  return viaMediaSource || crossOrigin === 'anonymous' || crossOrigin === 'use-credentials'
}
