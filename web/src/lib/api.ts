import { invoke } from '@tauri-apps/api/core'
import { media } from './media'

export type Kind = 'anime' | 'manga'
export interface Media { id: number; kind: Kind; title: string; cover_url: string | null }
export interface MediaDetail extends Media {
  description: string | null
  episodes: number | null
  chapters: number | null
  score: number | null
  genres: string[]
  status: string | null
  mal_id: number | null
  alt_titles: string[]
  next_airing: { episode: number; at: number } | null
  season: string | null
  season_year: number | null
  banner?: string | null
  format?: string | null
  duration?: number | null
  studios?: string[]
  popularity?: number | null
  favourites?: number | null
  tags?: string[]
  related?: { relation: string; media: Media; format: string | null }[]
  similar?: Media[]
  trailer?: string | null
  studio_list?: Studio[]
  origin?: string | null
  started?: string | null
  ended?: string | null
  cast?: Person[]
  staff?: Person[]
}
export interface Studio { id: number; name: string; main: boolean; animation: boolean }
/** A person in the credits; for a character, `voice` is the voice actor. */
export interface Person { id: number; name: string; image: string | null; role: string | null; voice?: Person | null }
export interface Work { media: Media; role: string | null; format: string | null; year: number | null; score: number | null }
export interface Credits { id: number; kind: string; name: string; image: string | null; about: string | null; facts: [string, string][]; works: Work[] }
export type PersonKind = 'staff' | 'character' | 'studio'
export const personPage = (kind: PersonKind, id: number) => invoke<Credits>('person_page', { kind, id })
export const cardInfo = (ids: number[]) => invoke<Card[]>('card_info', { ids })
export const autoFollow = (mediaId: number, title: string, cover: string | null, progress: number) => invoke<boolean>('auto_follow', { mediaId, title, cover, progress })
export interface RecItem {
  id: number; title: string; cover: string | null; genres: string[]; avg: number; eps: number; format: string; year: number; airing: string; aired?: number
}
export interface Rec { item: RecItem; score: number; matched: number; traits: string[]; because: string[]; planned: boolean; why?: [string, number][] }
export const reco = (userId: number, mode: 'for_you' | 'next', recent: [number, number][], refresh = false) =>
  invoke<Rec[]>('reco', { userId, mode, recent, refresh })
export interface Shelf { id: string; title: string; items: Rec[] }
export const recoFeed = (userId: number, recent: [number, number][], refresh = false) => invoke<Shelf[]>('reco_feed', { userId, recent, refresh })
/** Tell the recommender what you did with a suggestion: not interested, opened it, or changed your mind. */
export const recoFeedback = (id: number, action: 'dismiss' | 'open' | 'undo') => invoke<void>('reco_feedback', { id, action })
export interface Match { id: number; matched: number; traits: string[]; because: string[] }
/** How much you'd like each show, as a match percentage (0 when it can't be worked out). */
export const matchFor = (userId: number, ids: number[]) => invoke<Match[]>('match_for', { userId, ids })
export const rateMedia = (mediaId: number, score: number) => invoke<void>('rate_media', { mediaId, score })
export interface Viewer { id: number; name: string; avatar: string | null; score_format?: string; partial?: boolean }
export interface ListEntry { media: Media; status: string; progress: number; total: number | null; updated?: number; /** 0 to 100, 0 when unrated */ score?: number }

export interface Entry { title: string; url: string; image: string | null }
export interface EntryPage { entries: Entry[]; has_next: boolean }
export interface Chapter { name: string; url: string; date: number | null; scanlator: string | null }
export interface Detail {
  title: string | null; image: string | null; description: string | null; author: string | null
  genres: string[]; status: string | null; chapters: Chapter[]
}
export interface Subtitle { url: string; label: string }
export interface Skip { kind: string; start: number; end: number }
export interface Video { url: string; quality: string; headers: [string, string][]; subtitles: Subtitle[]; skips?: Skip[]; preferred?: boolean }
export interface Pref {
  key: string; kind: 'switch' | 'text' | 'list' | 'multi'; title: string; summary: string | null
  value: boolean | string | string[]; entries: string[]; entry_values: string[]; enabled: boolean
}
export interface PageImage { url: string; headers: [string, string][] }

export interface Installed {
  id: string; format: string; name: string; lang: string; kind: Kind; version: string
  nsfw: boolean; icon: string | null; repo: string | null
}
export interface IndexEntry {
  key: string; name: string; lang: string; kind: Kind; version: string; icon: string | null
  nsfw: boolean; format: string; code_url: string; manifest: unknown
}
export interface Listing { url: string; entries: (IndexEntry & { installed: boolean })[]; skipped: number }
export interface Link { media_id: number; kind: string; source_id: string; url: string; title: string }
export interface Download {
  id: number; media_id: number; kind: Kind; title: string; chapter: string; path: string
  state: string; done: number; total: number; cover: string | null; prio: number
}

// tracker
export const search = (query: string, kind: Kind) => invoke<Media[]>('search', { query, kind })
export const trending = (kind: Kind) => invoke<Media[]>('trending', { kind })
export const mediaDetail = (id: number) => invoke<MediaDetail>('media_detail', { id })
export const mediaTipData = (id: number) => invoke<MediaDetail>('media_tip', { id })
export const sessionCheck = () => invoke<Viewer | null>('session')
export const login = () => invoke<Viewer>('login')
export const logout = () => invoke<void>('logout')
export const myLists = (userId: number, kind: Kind) => invoke<ListEntry[]>('my_lists', { userId, kind })
export const wrappedLists = (userId: number, kind: Kind) => invoke<any[]>('wrapped_lists', { userId, kind })
export const savePng = (name: string, bytes: number[], folder?: string) => invoke<string>('save_png', { name, bytes, folder })
export interface ShareTarget { id: string; name: string; app: boolean }
export const shareTargets = () => invoke<ShareTarget[]>('share_targets')
export const shareOpen = (target: string, text: string) => invoke<string>('share_open', { target, text })
export const openPictures = (folder: string) => invoke<void>('open_pictures', { folder })
export const syncProgress = (mediaId: number, number: number, status?: string) =>
  invoke<void>('sync_progress', { mediaId, number, status: status ?? null })
export const skipTimes = (anilistId: number, malId: number | null, episode: number, length: number) =>
  invoke<Skip[]>('skip_times', { anilistId, malId, episode, length })
/** Filler and recap flags for an anime's episodes, from its MyAnimeList id. Empty when unknown. */
export const animeFillers = (malId: number) => invoke<{ number: number; filler: boolean; recap: boolean }[]>('anime_fillers', { malId })

// sources
export const repoList = () => invoke<string[]>('repo_list')
export interface EngineStatus { dir: string; java: string | null; python: string | null; jar: boolean; ready: boolean; running: boolean; missing: string[] }
export const engineStatus = () => invoke<EngineStatus>('engine_status')
export const engineSetup = () => invoke<EngineStatus>('engine_setup')
export const torrentOpen = (url: string) => invoke<string>('torrent_open', { url })
export const torrentProgress = () => invoke<[number, number, number, number] | null>('torrent_progress')
export const torrentStop = () => invoke<void>('torrent_stop')
export const stremioAdd = (url: string) => invoke<Installed>('stremio_add', { url })
export const repoAdd = (url: string) => invoke<Listing>('repo_add', { url })
export const repoBrowse = (url: string) => invoke<Listing>('repo_browse', { url })
export const repoRemove = (url: string) => invoke<void>('repo_remove', { url })
export const extInstall = (entry: IndexEntry, repo: string | null) => invoke<Installed[]>('ext_install', { entry, repo })
export const extList = () => invoke<Installed[]>('ext_list')
export const extRemove = (id: string) => invoke<void>('ext_remove', { id })
export const srcPopular = (id: string, page: number) => invoke<EntryPage>('src_popular', { id, page })
export const srcLatest = (id: string, page: number) => invoke<EntryPage>('src_latest', { id, page })
export const srcSearch = (id: string, query: string, page: number) => invoke<EntryPage>('src_search', { id, query, page })
export const srcDetail = (id: string, url: string) => invoke<Detail>('src_detail', { id, url })
export const srcVideos = (id: string, url: string) => invoke<Video[]>('src_videos', { id, url })
export const srcPages = (id: string, url: string) => invoke<PageImage[]>('src_pages', { id, url })
export const srcPrefs = (id: string) => invoke<Pref[]>('src_prefs', { id })
export const srcPrefSet = (id: string, key: string, value: boolean | string | string[]) => invoke<void>('src_pref_set', { id, key, value })
export const linkGet = (mediaId: number, kind: Kind) => invoke<Link | null>('link_get', { mediaId, kind })
export const linkSet = (link: Link) => invoke<void>('link_set', { link })
export const linkClear = (mediaId: number, kind: Kind) => invoke<void>('link_clear', { mediaId, kind })
export const settingGet = (key: string) => invoke<string | null>('setting_get', { key })
export const settingSet = (key: string, value: string) => invoke<void>('setting_set', { key, value })

// discover and release watching
export interface NextAiring { episode: number; at: number }
export interface Card {
  media: Media; format: string | null; episodes: number | null; chapters: number | null; status: string | null
  score: number | null; genres: string[]; next_airing: NextAiring | null; start: string | null
  aired_episode: number | null; aired_at: number | null
}
export interface CardPage { cards: Card[]; has_next: boolean }
export interface SeasonQuery { season?: string; year?: number; sort?: string; format?: string; genre?: string; status?: string; search?: string; page?: number }
export interface WatchRow {
  media_id: number; kind: Kind; title: string; cover: string | null; mode: 'finished' | 'episodes'
  status: string | null; last_episode: number; next_at: number | null; added: number; done: boolean
}
export interface Note { id: number; at: number; title: string; body: string; media_id: number | null; kind: Kind | null; seen: boolean }
export interface FindQuery { kind: Kind; search?: string; year?: number; sort?: string; format?: string; genre?: string; status?: string; page?: number }
export const browseFind = (query: FindQuery) => invoke<CardPage>('browse_find', { query })
export const browseSeason = (query: SeasonQuery) => invoke<CardPage>('browse_season', { query })
export const browseRecent = (page = 1) => invoke<CardPage>('browse_recent', { page })
export const browseSchedule = (from: number, to: number, page = 1) => invoke<CardPage>('browse_schedule', { from, to, page })
export const watchAdd = (m: { media_id: number; kind: Kind; title: string; cover: string | null }, mode: 'finished' | 'episodes' = 'finished') =>
  invoke<WatchRow>('watch_add', { mediaId: m.media_id, kind: m.kind, title: m.title, cover: m.cover, mode })
export const watchRemove = (mediaId: number, kind: Kind) => invoke<void>('watch_remove', { mediaId, kind })
export const watchList = () => invoke<WatchRow[]>('watch_list')
export const watchCheckNow = () => invoke<number>('watch_check_now')
export const notesList = () => invoke<Note[]>('notes_list')
export const notesSeen = () => invoke<void>('notes_seen')
export const notesClear = () => invoke<void>('notes_clear')

// films and series
export interface FilmMeta { imdb: string; kind: 'movie' | 'series'; title: string; year: string | null; poster: string | null; runtime: number | null; genres: string[] }
export interface Film extends FilmMeta { watchlist: boolean; liked: boolean; watched: boolean; rating: number | null; review: string | null }
export interface FilmTile extends FilmMeta { watchlist: boolean; liked: boolean; watched: boolean; rating: number | null }
export interface DiaryEntry { id: number; watched_on: string; rating: number | null; rewatch: boolean; review: string | null; tags: string | null; film: FilmMeta }
export interface FilmEpisode { season: number; number: number; title: string; released: string | null; thumbnail: string | null }
export interface FilmDetail extends Film {
  description: string | null; imdb_rating: string | null; cast: string[]; director: string[]; background: string | null
  released: string | null; status: string | null; trailer: string | null; episodes: FilmEpisode[]; diary: DiaryEntry[]
}
export interface FilmList { id: number; name: string; description: string | null; count: number; posters: string[] }
export interface FilmStats {
  watched: number; movies: number; series: number; hours: number; rated: number; average: number | null; liked: number
  watchlist: number; histogram: number[]; by_year: [string, number][]; top_genres: [string, number][]; this_year: number
}
export interface FilmPatch { watchlist?: boolean; liked?: boolean; watched?: boolean; rating?: number | null; review?: string | null }
export interface ImportReport { total: number; imported: number; skipped: number; not_found: string[] }
export const filmBrowse = (q: { kind: 'movie' | 'series'; catalog?: 'top' | 'year'; genre?: string; search?: string; skip?: number }) =>
  invoke<FilmTile[]>('film_browse', q)
export const filmDetail = (imdb: string, kind: 'movie' | 'series') => invoke<FilmDetail>('film_detail', { imdb, kind })
export const filmSet = (meta: FilmMeta, patch: FilmPatch) => invoke<Film>('film_set', { meta, patch })
export const filmLog = (meta: FilmMeta, watchedOn: string, rating: number | null, rewatch: boolean, review: string | null, tags: string | null) =>
  invoke<number>('film_log', { meta, watchedOn, rating, rewatch, review, tags })
export const filmDiary = (year?: string) => invoke<DiaryEntry[]>('film_diary', { year: year ?? null })
export const filmDiaryRemove = (id: number) => invoke<void>('film_diary_remove', { id })
export const filmShelf = (filter: string, kind?: 'movie' | 'series') => invoke<Film[]>('film_shelf', { filter, kind: kind ?? null })
export const filmStats = (year: string) => invoke<FilmStats>('film_stats', { year })
export const filmLists = () => invoke<FilmList[]>('film_lists')
export const filmListItems = (id: number) => invoke<Film[]>('film_list_items', { id })
export const filmListCreate = (name: string, description?: string) => invoke<number>('film_list_create', { name, description: description ?? null })
export const filmListEdit = (id: number, o: { name?: string; description?: string; delete?: boolean }) =>
  invoke<void>('film_list_edit', { id, name: o.name ?? null, description: o.description ?? null, delete: o.delete ?? null })
export const filmListToggle = (id: number, meta: FilmMeta, present: boolean) => invoke<void>('film_list_toggle', { id, meta, present })
export const filmInLists = (imdb: string) => invoke<number[]>('film_in_lists', { imdb })
export const filmExport = () => invoke<string>('film_export')
export const filmLbSync = (username: string) => invoke<ImportReport>('film_lb_sync', { username })
export const filmLbForget = () => invoke<void>('film_lb_forget')
export const filmExportSave = () => invoke<string>('film_export_save')
export const filmImport = (text: string, asWhat: string) => invoke<ImportReport>('film_import', { text, asWhat })

// player and downloads
export interface PlayRequest {
  video: Video; title: string; media_id: number; key: string; number: number
  skips: [number, number][]; auto_skip: boolean
}
export const mpvAvailable = () => invoke<boolean>('mpv_available')
export const resumeGet = (key: string) => invoke<number>('resume_get', { key })
export const resumeSet = (key: string, position: number) => invoke<void>('resume_set', { key, position })
export const resumeClear = (key: string) => invoke<void>('resume_clear', { key })
export const play = (req: PlayRequest) => invoke<void>('play', { req })
export interface DownloadRequest {
  media_id: number; kind: Kind; title: string; cover: string | null; chapter: string; source_id: string; url: string; video?: Video | null; alts?: Video[]; sub_words?: string[]
}
export const downloadStart = (req: DownloadRequest) => invoke<number>('download_start', { req })
export const downloadList = () => invoke<Download[]>('download_list')
export const downloadCancel = (id: number) => invoke<void>('download_cancel', { id })
export const downloadRemove = (id: number) => invoke<void>('download_remove', { id })
export const downloadPause = (id: number) => invoke<void>('download_pause', { id })
export const downloadResume = (id: number) => invoke<void>('download_resume', { id })
export const downloadRetry = (id: number) => invoke<void>('download_retry', { id })
export const downloadTop = (id: number) => invoke<void>('download_top', { id })
export const downloadPauseAll = () => invoke<void>('download_pause_all')
export const downloadResumeAll = () => invoke<void>('download_resume_all')
export const downloadConcurrency = () => invoke<number>('download_concurrency')
export const downloadSetConcurrency = (n: number) => invoke<number>('download_set_concurrency', { n })
/** The torrent link behind a download, or null for a direct link. */
export const downloadMagnet = (id: number) => invoke<string | null>('download_magnet', { id })
export const downloadSubs = (id: number) => invoke<{ label: string; path: string }[]>('download_subs', { id })
export const transcodeOpen = (url: string, headers: [string, string][]) =>
  invoke<{ playlist: string; subs: { label: string; path: string }[] } | null>('transcode_open', { url, headers })
export const transcodeSubs = (url: string, headers: [string, string][]) =>
  invoke<{ label: string; path: string }[]>('transcode_subs', { url, headers })
export const transcodeStop = () => invoke<void>('transcode_stop')
export const saveScreenshot = (name: string, png: string) => invoke<string>('save_screenshot', { name, png })
export const downloadFiles = (id: number) => invoke<string[]>('download_files', { id })
export const openFolder = (which: string) => invoke<void>('open_folder', { which })
export const downloadsDir = () => invoke<string>('downloads_dir')

/** Remote art through the Rust disk cache. Optional headers (e.g. Referer) ride along. */
export function img(url: string | null | undefined, headers?: [string, string][]): string {
  if (!url) return ''
  const base = media(url, 'kimg')
  if (!headers || headers.length === 0) return base
  return base + '?h=' + encodeURIComponent(JSON.stringify(Object.fromEntries(headers)))
}
/** A downloaded file, relative to the downloads folder. */
export const local = (rel: string) => media(rel, 'klocal')
