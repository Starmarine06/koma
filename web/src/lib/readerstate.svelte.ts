import type { Ctx } from './playback.svelte'

export interface ReaderPrefs { mode: 'paged' | 'webtoon'; fit: 'width' | 'height'; rtl: boolean; gap: number; spread: boolean; coverAlone: boolean }

const KEY = 'koma.reader'
function load(): ReaderPrefs {
  const d: ReaderPrefs = { mode: 'paged', fit: 'height', rtl: false, gap: 0, spread: false, coverAlone: true }
  try {
    const r = JSON.parse(localStorage.getItem(KEY) ?? '{}')
    return {
      mode: r.mode === 'webtoon' ? 'webtoon' : 'paged',
      fit: r.fit === 'width' ? 'width' : 'height',
      rtl: !!r.rtl,
      gap: Number.isFinite(r.gap) ? Math.min(40, Math.max(0, r.gap)) : 0,
      spread: !!r.spread,
      coverAlone: r.coverAlone === undefined ? d.coverAlone : !!r.coverAlone,
    }
  } catch { return d }
}

export const readerPrefs = $state<ReaderPrefs>(load())
export const saveReaderPrefs = () => localStorage.setItem(KEY, JSON.stringify($state.snapshot(readerPrefs)))

export const reader = $state({ open: false, ctx: null as Ctx | null, local: null as { id: number; chapter: string } | null })

export function openReader(ctx: Ctx, local: { id: number; chapter: string } | null = null) {
  reader.ctx = ctx
  reader.local = local
  reader.open = true
}
export function closeReader() {
  reader.open = false
  reader.ctx = null
  reader.local = null
}
