import * as api from './api'
import { chapterNumber, errText, pickVideo } from './util'
import { fallbackStreams } from './resolve'
import { toast } from './toast.svelte'
import { session, setProgress, entryFor } from './session.svelte'
import { data, downloadFor } from './data.svelte'
import { openReader } from './readerstate.svelte'
import { openPlayer, playerPrefs, getShowPrefs } from './playerstate.svelte'
import { showKey } from './playerlogic'
import { langWords } from './subs'
import { migrateResume } from './resumemigrate'
import { nextIndex } from './next'
import { openMedia } from './nav.svelte'

export interface Ctx {
  sourceId: string
  /** AniList id, or 0 when this title isn't tied to AniList. */
  media: api.Media | null
  malId: number | null
  title: string
  cover: string | null
  chapters: api.Chapter[]
  index: number
  total: number | null
}

export const playback = $state({ last: null as Ctx | null, busy: false })

const num = (c: Ctx, i = c.index) => chapterNumber(c.chapters[i], i, c.chapters.length)

async function pref(key: string, fb: string) {
  try { return (await api.settingGet(key)) ?? fb } catch { return fb }
}

export type PVideo = api.Video & { local?: boolean }

export interface Prepared { videos: PVideo[]; pick: number; number: number; key: string; via: string | null; cached?: boolean }

/** What worked for an episode last time (its streams and the one that played), kept so it can start straight away. */
const SAVED = 'koma.streams'
const FRESH_MS = 3 * 3600 * 1000 // stream links expire, so they are only trusted for a few hours
type Saved = { at: number; videos: PVideo[]; via: string | null; pick: string }
function savedAll(): Record<string, Saved> { try { return JSON.parse(localStorage.getItem(SAVED) || '{}') } catch { return {} } }
export function forgetStreams(key: string) { const m = savedAll(); delete m[key]; localStorage.setItem(SAVED, JSON.stringify(m)) }
/** Called when a stream actually plays: remembers which of the episode's streams it was. */
export function rememberStream(key: string, videos: PVideo[], idx: number, via: string | null) {
  const v = videos[idx]
  if (!v || v.local || v.url.startsWith('magnet:') || v.url.startsWith('http://127.0.0.1')) return
  const m = savedAll()
  m[key] = { at: Date.now(), videos: videos.filter((x) => !x.local && !x.url.startsWith('magnet:')), via, pick: v.url }
  const keep = Object.entries(m).sort((a, b) => b[1].at - a[1].at).slice(0, 150)
  try { localStorage.setItem(SAVED, JSON.stringify(Object.fromEntries(keep))) } catch { /* storage full: not essential */ }
}

/**
 * Resume key for a downloaded episode. The show page and the Downloads tab both play the same file, so both use
 * this key and share one position. Downloads without a media link fall back to their own id.
 */
export function downloadKey(d: { id: number; media_id: number; chapter: string }): string {
  return d.media_id ? `dl|${d.media_id}|${d.chapter}` : `dl|${d.id}`
}

/** Old keys a downloaded episode may have been resumed under: its id, and the source's chapter key. */
export function legacyDownloadKeys(downloadId: number, sourceId: string, chapterUrl: string): string[] {
  return [`dl|${downloadId}`, ...(sourceId ? [`${sourceId}|${chapterUrl}`] : [])]
}

/** The saved position for a downloaded episode, moved from its old keys if the shared key has none yet. */
export function downloadResume(d: { id: number; media_id: number; chapter: string }, sourceId: string, chapterUrl: string): Promise<number> {
  return migrateResume(
    { get: api.resumeGet, set: api.resumeSet, clear: api.resumeClear },
    downloadKey(d),
    legacyDownloadKeys(d.id, sourceId, chapterUrl),
  )
}

/** The saved position for a streamed episode. One saved while it was downloaded is moved back, so deleting the file keeps your place. */
export function streamResume(mediaId: number | undefined, sourceId: string, ch: { name: string; url: string }): Promise<number> {
  return migrateResume(
    { get: api.resumeGet, set: api.resumeSet, clear: api.resumeClear },
    `${sourceId}|${ch.url}`,
    mediaId ? [`dl|${mediaId}|${ch.name}`] : [],
  )
}

/** Finds the streams for one episode (or its downloaded file) plus anything the player needs to start it. */
export async function prepareEpisode(c: Ctx, index: number, local?: { id: number } | null): Promise<Prepared> {
  const ch = c.chapters[index]
  const number = num(c, index)
  let videos: PVideo[] = []
  let via: string | null = null
  const dl = local ? { id: local.id, state: 'done' } : c.media ? downloadFor(c.media.id, 'anime', ch.name) : undefined
  let downloaded: { id: number; media_id: number; chapter: string } | undefined
  if (!local && !(dl && dl.state === 'done')) await streamResume(c.media?.id, c.sourceId, ch)
  if (dl && dl.state === 'done') {
    // the Downloads tab only knows the id, so its record supplies the media and chapter for the shared key
    const row: api.Download | undefined = local
      ? (await api.downloadList().catch(() => [] as api.Download[])).find((x) => x.id === local.id)
      : (dl as api.Download)
    downloaded = row ? { id: row.id, media_id: row.media_id, chapter: row.chapter } : { id: dl.id, media_id: 0, chapter: '' }
    // moves a position saved under an old key over to the shared one, so Player finds it
    await downloadResume(downloaded, c.sourceId, ch.url)
    const [file] = await api.downloadFiles(dl.id)
    if (!file) throw new Error('That download has no video file')
    const subs = await api.downloadSubs(dl.id).catch(() => [])
    videos = [{ url: api.local(file), quality: 'Downloaded', headers: [], subtitles: subs.map((x) => ({ url: api.local(x.path), label: x.label })), local: true }]
  } else if (!local && (() => { const s = savedAll()[`${c.sourceId}|${ch.url}`]; return s && Date.now() - s.at < FRESH_MS && s.videos.length })()) {
    const s = savedAll()[`${c.sourceId}|${ch.url}`]
    const at = Math.max(0, s.videos.findIndex((x) => x.url === s.pick))
    return { videos: s.videos, pick: at, number, key: `${c.sourceId}|${ch.url}`, via: s.via, cached: true }
  } else {
    let failure: unknown = null
    try { videos = await api.srcVideos(c.sourceId, ch.url) } catch (e) { failure = e }
    if (videos.length === 0 && c.sourceId && (await pref('source_fallback', '1')) === '1') {
      // the linked source has nothing for this episode: look through the other installed sources
      toast('That source has no streams for this episode. Looking in your other sources…', 'info', 4000)
      const alt = await fallbackStreams(c.title, number, [c.sourceId])
      if (alt) { videos = alt.videos; via = alt.source.name; toast(`Playing from ${alt.source.name}`, 'ok', 3500) }
    }
    if (videos.length === 0) throw failure ?? new Error('No installed source has streams for this episode')
  }
  const first = pickVideo(videos, await pref('quality', 'auto'), await pref('stream_flavour', 'any'))
  return { videos, pick: Math.max(0, videos.indexOf(first!)), number, key: downloaded ? downloadKey(downloaded) : `${c.sourceId}|${ch.url}`, via }
}

/** Plays an episode in Koma's own player, or in mpv when that is chosen in Settings. */
export async function playEpisode(c: Ctx) {
  if (playback.busy) return
  playback.last = c
  if ((await pref('external_player', '0')) === '1') return playExternal(c)
  openPlayer(c)
}

/** Hands the stream to mpv. Kept for people who prefer it, and as a fallback when a stream won't play in Koma. */
export async function playExternal(c: Ctx, video?: api.Video) {
  if (playback.busy) return
  if (!data.mpv) { toast('mpv wasn’t found. Install it or set its path in Settings.', 'error', 7000); return }
  playback.busy = true
  try {
    const ch = c.chapters[c.index]
    const prep = await prepareEpisode(c, c.index)
    let v: api.Video | undefined = video
    if (!v) {
      v = prep.videos[prep.pick]
      if (prep.videos[0].local) {
        const rel = (await api.downloadFiles(downloadFor(c.media!.id, 'anime', ch.name)!.id))[0]
        const dir = await api.downloadsDir()
        v = { ...v, url: dir + '/' + rel }
      }
    }
    if (v.url.startsWith('magnet:')) {
      toast('Connecting to peers…', 'info', 4000)
      v = { ...v, url: await api.torrentOpen(v.url) }
    }
    const len = getShowPrefs(showKey(c.media?.id, c.title)).len ?? 0
    const known = [...(v.skips ?? []), ...(c.media || c.malId ? await api.skipTimes(c.media?.id ?? 0, c.malId, prep.number, len).catch(() => []) : [])]
    const skips = known.filter((x) => x.kind === 'op' || x.kind === 'mixed-op').slice(0, 1).map((x) => [x.start, x.end] as [number, number])
    playback.last = c
    await api.play({
      video: v,
      title: `${c.title} - ${ch.name}`,
      media_id: c.media?.id ?? 0,
      key: prep.key,
      number: prep.number,
      skips,
      auto_skip: (await pref('auto_skip', '0')) === '1',
    })
  } catch (e) {
    toast(errText(e), 'error', 7000)
  } finally {
    playback.busy = false
  }
}

/** Records an episode as watched on AniList (and locally) once, when the viewer is signed in. */
export async function markWatched(c: Ctx, number: number) {
  if (!c.media || !session.user) return
  const have = entryFor(c.media.id, c.media.kind)?.progress ?? 0
  if (number <= have) return
  try {
    // the last episode is what triggers "completed" and the score prompt, so the total has to be known: ask the list, then AniList
    let total = c.total ?? entryFor(c.media.id, c.media.kind)?.total ?? null
    if (total === null) {
      const md = await api.mediaDetail(c.media.id).catch(() => null)
      total = (c.media.kind === 'anime' ? md?.episodes : md?.chapters) ?? null
    }
    // setProgress waits for the list to load and refuses to lower progress, so nothing is written in those cases
    if (!(await setProgress(c.media, number, total))) return
    toast(`Episode ${number} marked watched on AniList`, 'ok')
    // a couple of episodes into a show that is still airing: follow it, so each new episode gets a reminder
    if (c.media.kind === 'anime' && number >= 2) {
      api.autoFollow(c.media.id, c.media.title, c.media.cover_url, number).then((on) => { if (on) toast(`Following ${c.media!.title}: you’ll hear when each new episode is out`, 'ok', 5000) }).catch(() => {})
    }
  } catch (err) {
    toast('Couldn’t sync progress: ' + errText(err), 'error')
  }
}

export interface PlayerEvt {
  state: string; position: number; duration: number; key: string; media_id: number; number: number; finished: boolean
}

export async function onPlayerEvent(e: PlayerEvt) {
  // events here come from mpv; Koma's own player reports through markWatched directly
  if (e.state !== 'closed' || !e.finished) return
  const c = playback.last
  if (!c || !c.media || e.media_id !== c.media.id) return
  await markWatched(c, e.number)
  // a late "closed" from an earlier mpv window must not start the episode after the one now showing
  if (e.number !== num(c)) return
  if (c.index > 0 && (await pref('autoplay_next', '0')) === '1') {
    toast('Playing the next episode…', 'info', 2500)
    setTimeout(() => playEpisode({ ...c, index: c.index - 1 }), 1500)
  }
}

/** Starts (or resumes) a title straight from a card: finds its linked source, picks the right episode and plays it. */
export async function continueMedia(m: { id: number; kind: api.Kind; title: string; cover_url: string | null }, openPage: () => void) {
  try {
    const link = await api.linkGet(m.id, m.kind)
    if (!link) { openPage(); return } // nothing linked yet: the title page finds a source first
    toast(`Opening ${m.title}…`, 'info', 1800)
    const [detail, d] = await Promise.all([api.srcDetail(link.source_id, link.url), api.mediaDetail(m.id).catch(() => null)])
    const chapters = detail.chapters
    if (!chapters.length) { openPage(); return }
    const nums = chapters.map((c, i) => chapterNumber(c, i, chapters.length))
    const progress = entryFor(m.id, m.kind)?.progress ?? 0
    const index = Math.max(0, nextIndex(chapters, nums, progress, m.id, m.kind))
    const c: Ctx = {
      sourceId: link.source_id, media: { id: m.id, kind: m.kind, title: m.title, cover_url: m.cover_url }, malId: d?.mal_id ?? null,
      title: m.title, cover: m.cover_url, chapters, index, total: m.kind === 'anime' ? (d?.episodes ?? null) : (d?.chapters ?? null),
    }
    if (m.kind === 'anime') await playEpisode(c)
    else readChapter(c)
  } catch (e) {
    toast(errText(e), 'error')
    openPage()
  }
}

/** What a card's play button does for an AniList title. */
export const playCard = (id: number, kind: api.Kind, title: string, cover: string | null) =>
  continueMedia({ id, kind, title, cover_url: cover }, () => openMedia(id, kind))

export function readChapter(c: Ctx) {
  openReader(c)
}

export async function downloadChapter(c: Ctx, kind: api.Kind) {
  const ch = c.chapters[c.index]
  try {
    let video: api.Video | null = null
    let alts: api.Video[] = []
    if (kind === 'anime') {
      // find the stream now (with the other-source fallback), so a failure shows up here instead of as a dead download
      toast(`Finding a stream for ${ch.name}…`, 'info', 2500)
      const prep = await prepareEpisode(c, c.index)
      video = prep.videos[prep.pick] ?? prep.videos[0] ?? null
      if (video && (video as PVideo).local) { toast('That episode is already downloaded.', 'info'); return }
      // backups: same audio (sub or dub) first, then the rest, so one broken server doesn't fail the download
      const audio = (v: api.Video) => (/dub/i.test(v.quality) ? 'dub' : 'sub')
      alts = prep.videos.filter((v) => v !== video).sort((a, b) => Number(audio(b) === audio(video!)) - Number(audio(a) === audio(video!)))
    }
    // only the subtitle languages the user chose are saved with the episode
    const codes: string[] = JSON.parse((await pref('dl_sub_langs', '')) || 'null') ?? [playerPrefs.subLang]
    const sub_words = codes.flatMap(langWords)
    await api.downloadStart({
      media_id: c.media?.id ?? 0, kind, title: c.title, cover: c.cover, chapter: ch.name, source_id: c.sourceId, url: ch.url, video, alts, sub_words,
    })
    toast(`Downloading ${ch.name}`, 'info', 2200)
  } catch (e) {
    toast(errText(e), 'error')
  }
}
