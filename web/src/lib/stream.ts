import { convertFileSrc } from '@tauri-apps/api/core'

/** A remote stream, playlist, segment or subtitle fetched through Koma with the headers the source needs. */
export function stream(url: string, headers?: [string, string][] | Record<string, string>): string {
  const base = convertFileSrc(url, 'kstream')
  const obj = Array.isArray(headers) ? Object.fromEntries(headers) : headers
  if (!obj || Object.keys(obj).length === 0) return base
  return base + '?h=' + encodeURIComponent(JSON.stringify(obj))
}

export type StreamKind = 'hls' | 'dash' | 'file'

export function streamKind(url: string): StreamKind {
  const u = url.toLowerCase().split('#')[0]
  const path = u.split('?')[0]
  if (path.endsWith('.m3u8') || /[?&/](m3u8|playlist\.m3u8)/.test(u) || path.includes('/hls')) return 'hls'
  if (path.endsWith('.mpd') || /[?&]format=mpd/.test(u)) return 'dash'
  return 'file'
}
