import { media } from './media'

/** A remote stream, playlist, segment or subtitle fetched through Koma with the headers the source needs. */
export function stream(url: string, headers?: [string, string][] | Record<string, string>): string {
  const base = media(url, 'kstream')
  const obj = Array.isArray(headers) ? Object.fromEntries(headers) : headers
  if (!obj || Object.keys(obj).length === 0) return base
  return base + '?h=' + encodeURIComponent(JSON.stringify(obj))
}

/** Makes every relative address in a DASH manifest absolute by pinning a base address at its top. */
export function absolutize(xml: string, url: string): string {
  const dir = url.split(/[?#]/)[0].replace(/[^/]*$/, '')
  const hasBase = /<MPD[^>]*>\s*(?:<ProgramInformation[\s\S]*?<\/ProgramInformation>\s*)?<BaseURL>/i.test(xml)
  if (hasBase) {
    return xml.replace(/(<MPD[^>]*>[\s\S]*?<BaseURL>)([^<]*)(<\/BaseURL>)/i, (_m, a, b, c) => a + new URL(b.trim(), dir).href + c)
  }
  return xml.replace(/(<MPD[^>]*>)/i, `$1<BaseURL>${dir.replace(/&/g, '&amp;')}</BaseURL>`)
}

export type StreamKind = 'hls' | 'dash' | 'file'

export function streamKind(url: string): StreamKind {
  const u = url.toLowerCase().split('#')[0]
  const path = u.split('?')[0]
  if (path.endsWith('.m3u8') || /[?&/](m3u8|playlist\.m3u8)/.test(u) || path.includes('/hls')) return 'hls'
  if (path.endsWith('.mpd') || /[?&]format=mpd/.test(u)) return 'dash'
  return 'file'
}
