// Subtitle parsing for the player. SRT and WebVTT become timed cues that the player draws itself;
// ASS/SSA is handed to JASSUB so styling and positioning survive.

export interface Cue { start: number; end: number; html: string }
export type SubFormat = 'ass' | 'vtt' | 'srt'

export function sniffFormat(text: string, url = ''): SubFormat {
  const head = text.slice(0, 2000)
  if (/^\s*\[Script Info\]/im.test(head) || /\[V4\+? Styles\]/i.test(head)) return 'ass'
  if (/^﻿?WEBVTT/.test(head)) return 'vtt'
  if (/\.(ass|ssa)(\?|$)/i.test(url)) return 'ass'
  return 'srt'
}

const ENT: Record<string, string> = { '&amp;': '&', '&lt;': '<', '&gt;': '>', '&quot;': '"', '&#39;': "'", '&nbsp;': ' ', '&lrm;': '', '&rlm;': '' }
const esc = (s: string) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;')

/** Keeps italics, bold and underline from the file and drops every other tag, so a subtitle can't inject markup. */
export function cleanCueText(raw: string): string {
  let t = raw.replace(/\{\[^}]*\}/g, '') // ASS-style overrides some SRT files carry
  t = t.replace(/&(amp|lt|gt|quot|#39|nbsp|lrm|rlm);/g, (m) => ENT[m] ?? m)
  const out: string[] = []
  let last = 0
  const re = /<\/?([a-zA-Z][a-zA-Z0-9]*)(?:[.\s][^>]*)?>/g
  let m: RegExpExecArray | null
  while ((m = re.exec(t))) {
    out.push(esc(t.slice(last, m.index)))
    const tag = m[1].toLowerCase()
    if (tag === 'i' || tag === 'b' || tag === 'u') out.push(m[0].startsWith('</') ? `</${tag}>` : `<${tag}>`)
    last = m.index + m[0].length
  }
  out.push(esc(t.slice(last)))
  return out.join('').replace(/\r?\n/g, '<br>').trim()
}

function stamp(s: string): number {
  const m = s.trim().replace(',', '.').match(/^(?:(\d+):)?(\d{1,2}):(\d{1,2})(?:\.(\d{1,3}))?$/)
  if (!m) return NaN
  return Number(m[1] ?? 0) * 3600 + Number(m[2]) * 60 + Number(m[3]) + Number((m[4] ?? '0').padEnd(3, '0')) / 1000
}

/** SRT and WebVTT share enough that one reader covers both. */
export function parseCues(text: string): Cue[] {
  const cues: Cue[] = []
  const blocks = text.replace(/^﻿/, '').replace(/\r\n?/g, '\n').split(/\n{2,}/)
  for (const b of blocks) {
    const lines = b.split('\n')
    const ti = lines.findIndex((l) => l.includes('-->'))
    if (ti < 0) continue
    const [a, rest] = lines[ti].split('-->')
    const start = stamp(a)
    const end = stamp((rest ?? '').trim().split(/\s+/)[0] ?? '')
    if (!Number.isFinite(start) || !Number.isFinite(end) || end <= start) continue
    const html = cleanCueText(lines.slice(ti + 1).join('\n').trim())
    if (html) cues.push({ start, end, html })
  }
  return cues.sort((x, y) => x.start - y.start)
}

/** Cues showing at time t. Cues can overlap, so scan back a little from a binary-searched position. */
export function activeAt(cues: Cue[], t: number): Cue[] {
  let lo = 0, hi = cues.length
  while (lo < hi) { const mid = (lo + hi) >> 1; if (cues[mid].start <= t) lo = mid + 1; else hi = mid }
  const out: Cue[] = []
  for (let i = lo - 1; i >= 0 && i > lo - 12; i--) if (cues[i].end > t) out.unshift(cues[i])
  return out
}


/** The words and timing of a styled (ASS) subtitle file, without the styling. */
export function assCues(text: string): Cue[] {
  const cues: Cue[] = []
  for (const line of text.replace(/\r\n?/g, '\n').split('\n')) {
    if (!line.startsWith('Dialogue:')) continue
    const parts = line.slice(9).split(',')
    if (parts.length < 10) continue
    const start = stamp(parts[1])
    const end = stamp(parts[2])
    const raw = parts.slice(9).join(',')
    // vector drawings are written as text in these files
    if (!Number.isFinite(start) || !Number.isFinite(end) || end <= start || /\\p[1-9]/.test(raw)) continue
    const html = cleanCueText(raw.replace(/\{[^}]*\}/g, '').replace(/\\[Nn]/g, '\n').replace(/\\h/g, ' ').trim())
    if (html) cues.push({ start, end, html })
  }
  return cues.sort((x, y) => x.start - y.start)
}

/** Cues written out as a WebVTT file, shifted by the viewer's subtitle delay. For screens that draw their own. */
export function toVtt(cues: Cue[], delay = 0): string {
  const at = (s: number) => {
    const ms = Math.round(Math.max(0, s) * 1000)
    const two = (n: number) => String(n).padStart(2, '0')
    return `${two(Math.floor(ms / 3600000))}:${two(Math.floor(ms / 60000) % 60)}:${two(Math.floor(ms / 1000) % 60)}.${String(ms % 1000).padStart(3, '0')}`
  }
  const body = shiftCues(cues, delay).map((c) => `${at(c.start)} --> ${at(c.end)}\n${c.html.replace(/<br>/g, '\n').replace(/&quot;/g, '"').replace(/&#39;/g, "'")}`)
  return `WEBVTT\n\n${body.join('\n\n')}\n`
}

/** Languages offered for subtitles, with the words a track label may use for each. */
export const SUB_LANGS: [string, string, string[]][] = [
  ['en', 'English', ['english']], ['ja', 'Japanese', ['japanese', '日本語']], ['es', 'Spanish', ['spanish', 'español', 'espanol']],
  ['pt', 'Portuguese', ['portuguese', 'português', 'portugues']], ['fr', 'French', ['french', 'français', 'francais']],
  ['de', 'German', ['german', 'deutsch']], ['it', 'Italian', ['italian', 'italiano']], ['ru', 'Russian', ['russian', 'русский']],
  ['ar', 'Arabic', ['arabic', 'العربية']],
]

/** Words that identify a language code in a track label (the code itself counts too, e.g. "en" or "eng"). */
export function langWords(code: string): string[] {
  const row = SUB_LANGS.find((l) => l[0] === code)
  return row ? row[2] : [code.toLowerCase()]
}

export function labelMatches(label: string, code: string): boolean {
  const l = label.toLowerCase()
  if (langWords(code).some((w) => l.includes(w))) return true
  return new RegExp(`(^|[^a-z])${code.toLowerCase()}([^a-z]|$)`).test(l)
}

/** Absolute addresses of the segments in an HLS subtitle playlist (the lines that aren't tags). */
export function hlsSubSegments(playlist: string, base: string): string[] {
  const out: string[] = []
  for (const raw of playlist.replace(/\r\n?/g, '\n').split('\n')) {
    const line = raw.trim()
    if (!line || line.startsWith('#')) continue
    try { out.push(new URL(line, base).href) } catch { /* not an address: skip it */ }
  }
  return out
}

/**
 * Seconds to add to a WebVTT segment's cue times so they line up with the playlist's timeline. HLS writes the
 * mapping in an X-TIMESTAMP-MAP header (MPEGTS on a 90 kHz clock against LOCAL). No mapping means no shift.
 */
export function vttTimestampOffset(text: string, videoStart = 0): number {
  const m = text.match(/^X-TIMESTAMP-MAP=(.*)$/m)
  if (!m) return 0
  const mpeg = m[1].match(/MPEGTS:(\d+)/)
  const local = m[1].match(/LOCAL:([\d:.,]+)/)
  if (!mpeg || !local) return 0
  const offset = Number(mpeg[1]) / 90000 - stamp(local[1]) - videoStart
  return Number.isFinite(offset) ? offset : 0
}

/** Moves every cue by `d` seconds, dropping any that end up before the start of the film. */
export function shiftCues(cues: Cue[], d: number): Cue[] {
  if (!d) return cues
  return cues.map((c) => ({ ...c, start: c.start + d, end: c.end + d })).filter((c) => c.end > 0)
}
