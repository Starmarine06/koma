import { stream, streamKind } from './stream'
import { prepareEpisode, type Ctx, type Prepared } from './playback.svelte'

/** The next episode, looked up and partly downloaded ahead of time so it starts the moment it's wanted. */
let warm: { ctx: Ctx; index: number; prep: Promise<Prepared> } | null = null

export function takeWarm(ctx: Ctx, index: number): Promise<Prepared> | null {
  if (warm && warm.ctx.sourceId === ctx.sourceId && warm.ctx.chapters === ctx.chapters && warm.index === index) {
    const p = warm.prep
    warm = null
    return p
  }
  return null
}
export const hasWarm = (ctx: Ctx, index: number) => !!warm && warm.ctx.chapters === ctx.chapters && warm.index === index

const text = async (u: string, h: [string, string][]) => (await fetch(stream(u, h))).text()
const abs = (rel: string, base: string) => { try { return new URL(rel, base).toString() } catch { return rel } }

/** Fetches the first stretch of an HLS stream through Koma's cache; the player's later requests are then answered from memory. */
async function preloadHls(url: string, headers: [string, string][], seconds: number) {
  let list = url
  let body = await text(url, headers)
  if (body.includes('#EXT-X-STREAM-INF')) {
    const lines = body.split('\n').map((l) => l.trim())
    // the player starts on the first listed level unless it measures otherwise, so that's the one to warm
    const i = lines.findIndex((l) => l.startsWith('#EXT-X-STREAM-INF'))
    const uri = lines.slice(i + 1).find((l) => l && !l.startsWith('#'))
    if (!uri) return
    list = abs(uri, url)
    body = await text(list, headers)
  }
  let got = 0
  let dur = 0
  const lines = body.split('\n').map((l) => l.trim())
  for (let i = 0; i < lines.length && got < 12 && dur < seconds; i++) {
    const m = /^#EXTINF:([\d.]+)/.exec(lines[i])
    if (!m) continue
    const uri = lines.slice(i + 1).find((l) => l && !l.startsWith('#'))
    if (!uri) break
    dur += parseFloat(m[1])
    got++
    await fetch(stream(abs(uri, list), headers)).then((r) => r.arrayBuffer()).catch(() => {})
  }
}

/** Looks up the episode after this one and pre-loads its first seconds. */
export function warmNext(ctx: Ctx, index: number) {
  if (index < 0 || index >= ctx.chapters.length || hasWarm(ctx, index)) return
  const prep = prepareEpisode(ctx, index)
  warm = { ctx, index, prep }
  prep.then(async (p) => {
    const v = p.videos[p.pick]
    if (!v || v.local || v.url.startsWith('magnet:')) return
    if (streamKind(v.url) === 'hls') await preloadHls(v.url, v.headers, 30)
  }).catch(() => { if (warm?.index === index) warm = null })
}
