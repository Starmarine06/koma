import type { Ctx } from './playback.svelte'

export interface PlayerPrefs {
  volume: number; muted: boolean; speed: number
  fit: 'contain' | 'cover'
  subSize: number // percent
  subBg: 'none' | 'shadow' | 'box'
  subLift: number // percent of the picture height kept clear at the bottom
  subDefault: boolean
  subLang: string
  subFont: 'sans' | 'serif' | 'mono' | 'casual'
  subColor: string // css colour
  subWeight: 400 | 600 | 800
  subBoxOpacity: number // percent, for the box style
  skipSeconds: number // the J/L keys and skip buttons
  arrowSeconds: number // the arrow keys
  hideDelay: number // seconds before the controls hide
  dblClick: 'fullscreen' | 'play' | 'none'
  wheel: 'volume' | 'seek' | 'none'
  timeMode: 'both' | 'elapsed' | 'remaining'
  autoFullscreen: boolean
  askScoreAt: 85 | 90 | 95 | 100 // percent of the last episode; 100 is when it ends
  brightness: number; contrast: number; saturation: number // percent
  boost: 1 | 1.5 | 2 // extra loudness on top of the volume (downloads and HLS only)
  night: boolean // night mode: compressor and a voice lift so dialogue stays clear at low volume
  skipFiller: boolean // autoplay and Next pass over filler episodes (anime with a MAL id)
}

const KEY = 'koma.player'
export const playerDefaults: PlayerPrefs = {
  volume: 1, muted: false, speed: 1, fit: 'contain', subSize: 100, subBg: 'shadow', subLift: 6, subDefault: true, subLang: 'en',
  subFont: 'sans', subColor: '#ffffff', subWeight: 600, subBoxOpacity: 72, skipSeconds: 10, arrowSeconds: 5, hideDelay: 2.8,
  dblClick: 'fullscreen', wheel: 'volume', timeMode: 'both', autoFullscreen: false, askScoreAt: 85, brightness: 100, contrast: 100, saturation: 100, boost: 1, night: false, skipFiller: false,
}

export function sanitizePlayer(r: Record<string, any>): PlayerPrefs {
  const d = playerDefaults
  const n = (v: unknown, lo: number, hi: number, fb: number) => (typeof v === 'number' && Number.isFinite(v) ? Math.min(hi, Math.max(lo, v)) : fb)
  const pick = <T,>(v: unknown, ok: readonly T[], fb: T): T => (ok.includes(v as T) ? (v as T) : fb)
  return {
    volume: n(r.volume, 0, 1, d.volume),
    muted: !!r.muted,
    speed: n(r.speed, 0.25, 4, 1),
    fit: r.fit === 'cover' ? 'cover' : 'contain',
    subSize: n(r.subSize, 50, 250, 100),
    subBg: pick(r.subBg, ['none', 'shadow', 'box'] as const, 'shadow'),
    subLift: n(r.subLift, 0, 40, 6),
    subDefault: r.subDefault !== false,
    subLang: typeof r.subLang === 'string' && r.subLang ? r.subLang.slice(0, 12) : 'en',
    subFont: pick(r.subFont, ['sans', 'serif', 'mono', 'casual'] as const, d.subFont),
    subColor: typeof r.subColor === 'string' && /^#[0-9a-f]{6}$/i.test(r.subColor) ? r.subColor : d.subColor,
    subWeight: pick(r.subWeight, [400, 600, 800] as const, d.subWeight),
    subBoxOpacity: n(r.subBoxOpacity, 0, 100, d.subBoxOpacity),
    skipSeconds: pick(r.skipSeconds, [5, 10, 15, 30, 60] as const, 10),
    arrowSeconds: pick(r.arrowSeconds, [2, 5, 10, 15] as const, 5),
    hideDelay: n(r.hideDelay, 1, 10, d.hideDelay),
    dblClick: pick(r.dblClick, ['fullscreen', 'play', 'none'] as const, d.dblClick),
    wheel: pick(r.wheel, ['volume', 'seek', 'none'] as const, d.wheel),
    timeMode: pick(r.timeMode, ['both', 'elapsed', 'remaining'] as const, d.timeMode),
    autoFullscreen: !!r.autoFullscreen,
    askScoreAt: pick(r.askScoreAt, [85, 90, 95, 100] as const, d.askScoreAt),
    brightness: n(r.brightness, 50, 150, 100), contrast: n(r.contrast, 50, 150, 100), saturation: n(r.saturation, 0, 200, 100),
    boost: pick(r.boost, [1, 1.5, 2] as const, 1),
    night: !!r.night,
    skipFiller: !!r.skipFiller,
  }
}

// Bump to force volume back to 100% and unmuted once (a stuck low volume was saved before).
const VOLUME_RESET = '2'
function load(): PlayerPrefs {
  try {
    const p = sanitizePlayer(JSON.parse(localStorage.getItem(KEY) ?? '{}'))
    if (localStorage.getItem(KEY + '.audio') !== VOLUME_RESET) {
      p.volume = 1
      p.muted = false
      localStorage.setItem(KEY + '.audio', VOLUME_RESET)
      localStorage.setItem(KEY, JSON.stringify(p))
    }
    return p
  } catch { return { ...playerDefaults } }
}

export const SUB_FONTS: Record<PlayerPrefs['subFont'], string> = {
  sans: 'var(--font-ui)', serif: 'Georgia, "Times New Roman", serif', mono: '"Cascadia Mono", Consolas, monospace', casual: '"Trebuchet MS", "Segoe UI", sans-serif',
}

export const playerPrefs = $state<PlayerPrefs>(load())
export const savePlayerPrefs = () => localStorage.setItem(KEY, JSON.stringify($state.snapshot(playerPrefs)))

// pip: the video is out in the mini window, so the player screen steps aside and the app stays usable
export const player = $state({ open: false, pip: false, ctx: null as Ctx | null, local: null as { id: number; chapter: string } | null })

export function openPlayer(ctx: Ctx, local: { id: number; chapter: string } | null = null) {
  const set = () => { player.ctx = ctx; player.local = local; player.open = true }
  if (player.open && player.pip) {
    // starting something new while the mini player is up: drop the old player (this closes the mini window), then open fresh
    player.open = false
    setTimeout(set, 0)
    return
  }
  set()
}
export function closePlayer() {
  player.open = false
  player.pip = false
  player.ctx = null
  player.local = null
}

/** What the viewer picked for one show, remembered across episodes and restarts. */
export interface ShowPrefs {
  sub?: string // subtitle label, or 'off'
  sub2?: string // second subtitle label, or 'off'
  subDelay?: number // seconds
  audio?: string // audio track label
  quality?: string // picture size label such as '720p', or 'Auto'
  len?: number // episode length in seconds, used to look up skip times before the stream starts
}
const showStore = (key: string) => 'koma.show.' + key
export function getShowPrefs(key: string): ShowPrefs {
  try { return JSON.parse(localStorage.getItem(showStore(key)) ?? '{}') as ShowPrefs } catch { return {} }
}
export function setShowPrefs(key: string, patch: ShowPrefs) {
  try { localStorage.setItem(showStore(key), JSON.stringify({ ...getShowPrefs(key), ...patch })) } catch { /* storage full or blocked */ }
}
