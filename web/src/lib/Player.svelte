<script lang="ts">
  import { untrack } from 'svelte'
  import * as api from './api'
  import Icon from './Icon.svelte'
  import { player, playerPrefs, savePlayerPrefs, playerDefaults, SUB_FONTS, getShowPrefs, setShowPrefs, type ShowPrefs } from './playerstate.svelte'
  import { matchLabel, stepVolume, countdownStep, shouldReconnect, showKey, audioLabels, pickAudio, STALL_MS, castVideo } from './playerlogic'
  import { NIGHT, nightRoute, canRouteSound, type NightNode } from './nightgraph'
  import { tagFor, fillerNumbers, nextUnskipped, type EpisodeFlag } from './fillerlogic'
  import { loadFillers } from './fillers'
  import { logPlayed } from './activity.svelte'
  import { prepareEpisode, rememberStream, forgetStreams, markWatched, playExternal, type PVideo, type Ctx } from './playback.svelte'
  import { stream, streamKind, absolutize } from './stream'
  import { rating } from './rating.svelte'
  import { media, isMedia } from './media'
  import { activeAt, cleanCueText, hlsSubSegments, labelMatches, parseCues, shiftCues, sniffFormat, vttTimestampOffset, type Cue, assCues, toVtt } from './subs'
  import { clock, errText, chapterNumber } from './util'
  import { data } from './data.svelte'
  import { touch } from './recent.svelte'
  import { record } from './history.svelte'
  import { takeWarm, warmNext } from './warm'
  import CastPanel from './CastPanel.svelte'
  import PartyPanel from './PartyPanel.svelte'
  import { party, onBeat, send as sendBeat } from './party.svelte'
  import { isNews, expectedAt, DRIFT, type Beat } from './party'
  import { actionFor, keysOf, pretty, hint } from './keys.svelte'
  const HELP: [string, string][] = [['p-toggle', 'Play or pause'], ['p-seek-fwd', 'Seek forward'], ['p-seek-back', 'Seek back'], ['p-skip-fwd', 'Skip forward'], ['p-skip-back', 'Skip back'], ['p-vol-up', 'Volume up'], ['p-vol-down', 'Volume down'], ['p-mute', 'Mute'], ['p-fullscreen', 'Full screen'], ['p-pip', 'Picture in picture'], ['p-subs', 'Subtitles on or off'], ['p-sub-earlier', 'Subtitles earlier'], ['p-sub-later', 'Subtitles later'], ['p-speed-down', 'Slower'], ['p-speed-up', 'Faster'], ['p-frame-fwd', 'Next frame (paused)'], ['p-next', 'Next episode'], ['p-prev', 'Previous episode'], ['p-skip-intro', 'Skip opening or ending'], ['p-episodes', 'Episode list'], ['p-shot', 'Screenshot'], ['p-close', 'Close menu / leave full screen / close']]
  import { toast } from './toast.svelte'
  import { invoke } from '@tauri-apps/api/core'
  import { emit, listen } from '@tauri-apps/api/event'

  let { onclose }: { onclose: () => void } = $props()

  const ctx = $derived(player.ctx as Ctx)
  const chapters = $derived(ctx.chapters)
  let index = $state(untrack(() => player.ctx?.index ?? 0))
  const chapter = $derived(chapters[index])
  // filler labels (anime with a MyAnimeList id) and the next episode, which skips filler when that's on
  let fillers = $state<EpisodeFlag[]>([])
  const chapterNums = $derived(chapters.map((c, i) => chapterNumber(c, i, chapters.length)))
  const chapterTags = $derived(chapterNums.map((n) => tagFor(fillers, n)))
  const nextIdx = $derived(player.local ? -1 : nextUnskipped(index, chapterNums, playerPrefs.skipFiller, fillerNumbers(fillers)))
  const hasNext = $derived(nextIdx >= 0)
  const hasPrev = $derived(index < chapters.length - 1 && !player.local)

  // ---- elements and engines (not reactive) ----
  let root: HTMLDivElement | undefined = $state()
  let el: HTMLVideoElement | undefined = $state()
  let hls: any = null
  let dash: any = null
  let jassub: any = null
  let blobUrl = ''
  let token = 0

  // ---- episode state ----
  let loading = $state(true)
  let error = $state('')
  let videos = $state<PVideo[]>([])
  let vIdx = $state(0)
  type Seg = api.Skip & { est?: boolean }
  let skips = $state<Seg[]>([])
  let skipsRequested = false
  let via = $state<string | null>(null)
  let number = $state(0)
  let key = ''
  let resumeAt = 0

  // ---- playback state ----
  let playing = $state(false)
  let buffering = $state(true)
  let swarm = $state('')
  let ended = $state(false)
  let time = $state(0)
  let duration = $state(0)
  let bufferedTo = $state(0)
  let speed = $state(playerPrefs.speed)
  let fullscreen = $state(false)
  let osd = $state('')
  let osdTimer: number | undefined
  let seeking = $state(false)
  let hoverAt = $state<number | null>(null)
  let upNext = $state<number | null>(null)
  let upNextTimer: number | undefined
  // ---- resilience, memory and small bits of state ----
  let clickTimer: number | undefined // a single click waits briefly in case it becomes a double click
  let stallTimer: number | undefined
  let stallRetries = 0
  let subWant: string | undefined // subtitle choice to restore when the next stream attaches ('off', a label, or undefined for the default)
  let sub2Want: string | undefined // the same for the second subtitle
  let sub2Pending: string | undefined // a remembered second subtitle that an HLS stream lists only after it loads
  const currentSub2Label = () => (sub2Id === 'off' ? 'off' : (tracks.find((t) => t.id === sub2Id)?.label ?? 'off'))
  let embeddedWant: string | undefined // a label to find among the stream's own subtitle tracks once they are listed
  let advanced = false // this episode was reached by going to the next one (used before the previous one counts as watched)
  let shown = { name: '', url: '', number: 0 } // the episode on screen, so progress is saved against the right one
  let offerAt = 0 // resume point to offer "Start over" for, set when a saved position is applied
  let startOverAt = $state<number | null>(null)
  let startOverTimer: number | undefined
  let boostGain: GainNode | null = null
  let boostCtx: AudioContext | null = null
  // the video's sound source and the night chain, built once per element with the context above
  let graphNodes: { src: MediaElementAudioSourceNode; voice: BiquadFilterNode; comp: DynamicsCompressorNode; makeup: GainNode } | null = null
  const showPrefs = (): ShowPrefs => getShowPrefs(showKey(ctx.media?.id, ctx.title))
  const rememberShow = (patch: ShowPrefs) => setShowPrefs(showKey(ctx.media?.id, ctx.title), patch)
  const currentSubLabel = () => (subId === 'off' ? 'off' : (tracks.find((t) => t.id === subId)?.label ?? 'off'))

  // ---- ui state ----
  let chrome = $state(true)
  let chromeTimer: number | undefined
  let menu = $state<'none' | 'settings' | 'subs' | 'episodes' | 'help'>('none')

  // ---- tracks ----
  type Level = { id: number; label: string }
  let levels = $state<Level[]>([])
  let level = $state(-1)
  let audio = $state<Level[]>([])
  let audioSel = $state(0)
  type SubTrack = { id: string; label: string; kind: 'ext' | 'hls' | 'file'; url?: string; idx?: number; text?: string; local?: boolean }
  let tracks = $state<SubTrack[]>([])
  let subId = $state('off')
  let subHtml = $state<string[]>([])
  let subDelay = $state(0)
  let cues: Cue[] = []
  let subRaf = 0
  let subToken = 0
  // second subtitle, shown at the top. Styled (ASS) tracks are drawn on the picture, so they stay single.
  let sub2Id = $state('off')
  let subHtml2 = $state<string[]>([])
  let cues2: Cue[] = []
  let subRaf2 = 0
  let sub2Token = 0
  let subAss = $state(false)

  const cur = $derived(videos[vIdx])
  const remaining = $derived(Math.max(0, duration - time))
  const activeSkip = $derived(skips.find((s) => time >= s.start - 0.25 && time < s.end - 1))
  const skipLabel = (s: Seg) => (s.est ? 'Skip (estimated) ' : 'Skip ') + (/ed/.test(s.kind) ? 'ending' : s.kind === 'recap' ? 'recap' : 'opening')
  const title = $derived(`${ctx.title}`)

  // ================= loading =================

  $effect(() => {
    const i = index
    untrack(() => start(i))
  })

  async function start(i: number) {
    const my = ++token
    await saveResume()
    teardown()
    loading = true
    error = ''
    ended = false
    cancelUpNext()
    time = 0; duration = 0; bufferedTo = 0; playing = false; buffering = true
    tracks = []; subId = 'off'; subHtml = []; cues = []; levels = []; audio = []; level = -1
    clearSub2(); sub2Pending = undefined; subAss = false
    subDelay = showPrefs().subDelay ?? 0
    startOverAt = null; clearTimeout(startOverTimer); stallRetries = 0; disarmStall()
    watchedMarked = false
    // hold the score question until the point in the episode chosen in Settings
    if (!rating.media) rating.wait = true
    swarm = ''
    try {
      const prep = await (takeWarm(ctx, i) ?? prepareEpisode(ctx, i, player.local)).catch(() => prepareEpisode(ctx, i, player.local))
      if (my !== token) return
      fromSaved = !!prep.cached; remembered = false
      videos = prep.videos; vIdx = prep.pick; number = prep.number; key = prep.key; via = prep.via
      // the episode that was on screen before this one. Filler skipped on the way is never on screen, so it is never marked.
      const leftNumber = shown.number
      shown = { name: chapters[i]?.name ?? '', url: chapters[i]?.url ?? '', number: prep.number }
      // only when this episode was reached by going forward is the one before it done (so jumping ahead in the list doesn't mark a run of episodes watched)
      const reachedByNext = advanced
      advanced = false
      if (reachedByNext && leftNumber > 0 && leftNumber < prep.number) markWatched(ctx, Math.floor(leftNumber))
      skips = []; skipsRequested = false; skippedAuto.clear()
      applySourceSkips()
      resumeAt = await api.resumeGet(key).catch(() => 0)
      if (resumeAt > 5) offerAt = resumeAt
      subWant = showPrefs().sub
      sub2Want = showPrefs().sub2
      skipLoad = !player.local && (await api.settingGet('skip_load').catch(() => null)) === '1'
      if (skipLoad) {
        // the opening and ending must be known before the stream starts, or they'd already be downloading
        try {
          const online = await Promise.race([api.skipTimes(ctx.media?.id ?? 0, ctx.malId, number, showPrefs().len ?? 0), new Promise<[]>((r) => setTimeout(() => r([]), 4000))])
          if (my === token) merge(online)
        } catch { /* unknown title: nothing to leave out */ }
        const op = skips.find((x) => group(x.kind) === 'op' && !x.est)
        if (op && op.start <= 3 && resumeAt < op.end) resumeAt = op.end
      }
      loading = false
      await attach(my)
    } catch (e) {
      if (my === token) { error = errText(e); loading = false; buffering = false }
    }
  }

  function teardown() {
    clearTimeout(subRaf)
    clearInterval(healthTimer)
    releaseThumb() // the next episode must not show this one's previews
    try { hls?.destroy() } catch { /* already gone */ }
    try { dash?.destroy?.() } catch { /* already gone */ }
    try { jassub?.destroy?.() } catch { /* already gone */ }
    hls = dash = jassub = null
    if (blobUrl) { URL.revokeObjectURL(blobUrl); blobUrl = '' }
    if (el) { el.removeAttribute('src'); el.load() }
    api.transcodeStop().catch(() => {})
  }

  /** Playlists and segments can't be fetched by the page with a Referer, so every request goes through Koma. */
  function proxiedLoader(Hls: any, headers: [string, string][]) {
    const Base = Hls.DefaultConfig.loader
    return class extends Base {
      load(context: any, config: any, callbacks: any) {
        const original = context.url
        const wrapped = {
          ...callbacks,
          onSuccess: (response: any, stats: any, ctx2: any, net: any) => {
            // relative entries in a playlist resolve against where the request really ended up
            const fin = net?.getResponseHeader?.('x-final-url') || original
            response.url = fin
            ctx2.url = fin
            callbacks.onSuccess(response, stats, ctx2, net)
          },
        }
        context.url = stream(original, headers)
        super.load(context, config, wrapped)
      }
    }
  }

  /** The file on disk behind a klocal address. */
  async function localPath(u: string): Promise<string> {
    // the file's path is the last, fully encoded, segment
    const rel = decodeURIComponent(new URL(u).pathname.split('/').pop() ?? '')
    return `${await api.downloadsDir()}/${rel}`
  }

  // Read far ahead, keep plenty behind, retry hard, and step the quality down early rather than stall.
  const HLS_BUFFER = {
    maxBufferLength: 120, maxMaxBufferLength: 240, maxBufferSize: 120 * 1000 * 1000, maxBufferHole: 0.5,
    backBufferLength: 20, startFragPrefetch: true, abrBandWidthFactor: 0.7, abrBandWidthUpFactor: 0.45,
    abrEwmaFastVoD: 2, abrEwmaSlowVoD: 8, testBandwidth: true, capLevelToPlayerSize: false,
    fragLoadPolicy: { default: { maxTimeToFirstByteMs: 15000, maxLoadTimeMs: 120000, timeoutRetry: { maxNumRetry: 6, retryDelayMs: 500, maxRetryDelayMs: 4000 }, errorRetry: { maxNumRetry: 8, retryDelayMs: 500, maxRetryDelayMs: 4000 } } },
  }

  /** Every second: if the picture is about to run dry, drop to a lighter version; once there is room, let auto climb again. */
  let healthTimer: number | undefined
  function watchHealth() {
    clearInterval(healthTimer)
    healthTimer = window.setInterval(() => {
      if (!hls || !el || el.paused || level !== -1) return
      let ahead = 0
      for (let i = 0; i < el.buffered.length; i++) if (el.buffered.start(i) <= el.currentTime + 0.3 && el.buffered.end(i) > el.currentTime) ahead = el.buffered.end(i) - el.currentTime
      const cur = hls.currentLevel
      if (ahead < 7 && cur > 0 && !el.ended) hls.nextLevel = cur - 1
    }, 1000)
  }

  async function attach(my: number) {
    if (!el) return
    let v = videos[vIdx]
    const headers = v.headers
    buffering = true
    error = ''
    teardownEngines()
    curSrc = null
    partyReady = false
    if (v.url.startsWith('magnet:')) {
      swarm = 'Finding peers…'
      const poll = setInterval(async () => {
        const p = await api.torrentProgress().catch(() => null)
        if (p) swarm = `${p[2]} peers · ${(p[3] / 1e6).toFixed(1)} MB/s · ${p[1] ? Math.round((p[0] / p[1]) * 100) : 0}%`
      }, 1000)
      try {
        const local = await api.torrentOpen(v.url)
        if (my !== token) return
        v = { ...v, url: local, local: true }
        videos[vIdx] = v
      } catch (e) {
        if (my === token) fail(errText(e))
        return
      } finally { clearInterval(poll) }
    }
    let kind = v.local ? 'file' : streamKind(v.url)
    let converted = false
    let convSubs: { url: string; label: string }[] = []
    let pendingSubs: (() => Promise<{ url: string; label: string }[]>) | undefined
    if (kind === 'file' && (v.local || v.url.startsWith('http://127.0.0.1') || /\.(mkv|avi|mov|ts|wmv|flv)(\?|#|$)/i.test(v.url))) {
      // anything the built-in player can't decode (HEVC, AC3/DTS, ...) is converted on the fly
      swarm = 'Checking the video format…'
      try {
        const src = v.local && isMedia(v.url, 'klocal') ? await localPath(v.url) : v.url
        const conv = src ? await api.transcodeOpen(src, v.local ? [] : v.headers) : null
        if (my !== token) return
        if (conv) {
          const ktrans = (p: string) => media('x', 'ktrans').replace(/x$/, p)
          v = { ...v, url: ktrans(conv.playlist), local: true }
          const asTrack = (s: { label: string; path: string }) => ({ url: ktrans(s.path), label: s.label })
          convSubs = conv.subs.map(asTrack)
          const hdrs = v.local ? [] : headers
          if (!convSubs.length && src) pendingSubs = async () => (await api.transcodeSubs(src, hdrs)).map(asTrack)
          kind = 'hls'; converted = true
        }
      } catch (e) {
        if (my === token) toast(`Couldn't convert this video: ${errText(e)}`, 'error', 6000)
      }
      swarm = ''
    }
    const want = subWant
    subWant = undefined
    setupSubs(v, want, convSubs)
    applySub2Want(sub2Want)
    sub2Want = undefined
    if (pendingSubs) {
      const chosen = subToken
      pendingSubs().then((list) => {
        if (my !== token || !list.length) return
        // leave a choice the viewer made in the meantime alone, and just add the new tracks to the menu
        if (subToken === chosen) setupSubs(v, want, list)
        else tracks = [...tracks, ...list.map((s, i): SubTrack => ({ id: 'conv' + i, label: s.label, kind: 'ext', url: s.url, local: true }))]
      }).catch(() => {})
    }
    try {
      if (kind === 'hls') {
        const { default: Hls } = await import('hls.js')
        if (my !== token) return
        if (Hls.isSupported()) {
          hls = new Hls({ startPosition: resumeAt > 5 ? resumeAt : -1, ...HLS_BUFFER, loader: (converted ? Hls.DefaultConfig.loader : proxiedLoader(Hls, headers)) as any, enableWorker: true })
          let retries = 0
          hlsStart = 0
          hls.on(Hls.Events.INIT_PTS_FOUND, (_e: unknown, d: any) => {
            const p = d?.initPTS
            if (d?.id === 'main' && p) hlsStart = typeof p === 'number' ? p / (d.timescale || 90000) : p.baseTime / p.timescale
          })
          hls.on(Hls.Events.MANIFEST_PARSED, () => {
            const heights = hls.levels.map((l: any, i: number) => ({ i, h: l.height || 0, b: l.bitrate || 0 }))
            levels = heights.sort((a: any, b: any) => b.h - a.h || b.b - a.b).map((x: any) => ({ id: x.i, label: x.h ? `${x.h}p` : `${Math.round(x.b / 1000)} kbps` }))
            level = -1
            applyQualityPref()
            play()
          })
          hls.on(Hls.Events.AUDIO_TRACKS_UPDATED, () => {
            const labels = audioLabels(hls.audioTracks.map((t: any) => ({ name: t.name, lang: t.lang })))
            audio = labels.map((label, i) => ({ id: i, label }))
            audioSel = hls.audioTrack
            applyAudioPref()
          })
          hls.on(Hls.Events.SUBTITLE_TRACKS_UPDATED, () => {
            const embedded = hls.subtitleTracks.map((t: any, i: number): SubTrack => ({ id: 'hls' + i, label: t.name || t.lang || `Subtitles ${i + 1}`, kind: 'hls', idx: i, url: t.url }))
            tracks = [...tracks.filter((t) => t.kind !== 'hls'), ...embedded]
            const want = embeddedWant
            embeddedWant = undefined
            const hit = want && want !== 'off' && subId === 'off' ? matchLabel(embedded.map((t: SubTrack) => t.label), want) : -1
            if (hit >= 0) selectSub(embedded[hit].id)
            if (sub2Pending !== undefined) applySub2Want(sub2Pending)
          })
          hls.on(Hls.Events.ERROR, (_e: unknown, d: any) => {
            if (!d.fatal) return
            if (d.type === Hls.ErrorTypes.NETWORK_ERROR && retries++ < 2) { hls.startLoad(); return }
            if (d.type === Hls.ErrorTypes.MEDIA_ERROR && retries++ < 3) { hls.recoverMediaError(); return }
            fail(`The stream stopped (${d.details || d.type}).`)
          })
          curSrc = { url: v.url, kind: 'hls', headers: converted ? [] : headers, converted }
          hls.loadSource(v.url)
          hls.attachMedia(el)
          watchHealth()
          return
        }
      } else if (kind === 'dash') {
        const dashjs = await import('dashjs')
        if (my !== token) return
        const mp = dashjs.MediaPlayer().create()
        dash = mp
        // The manifest goes through Koma too. Relative addresses in it are made absolute first, because the
        // copy the player reads has no useful location of its own.
        const text = await (await fetch(stream(v.url, headers))).text()
        if (my !== token) return
        blobUrl = URL.createObjectURL(new Blob([absolutize(text, v.url)], { type: 'application/dash+xml' }))
        mp.updateSettings({ streaming: { buffer: { fastSwitchEnabled: true }, text: { defaultEnabled: false } } })
        mp.addRequestInterceptor((req: any) => {
          if (!req.url.startsWith('blob:') && !isMedia(req.url, 'kstream')) req.url = stream(req.url, headers)
          return Promise.resolve(req)
        })
        mp.on('streamInitialized', () => {
          try {
            const reps: any[] = mp.getRepresentationsByType('video') ?? []
            levels = reps.map((r) => ({ id: r.index ?? r.id, label: r.height ? `${r.height}p` : `${Math.round((r.bitrateInKbit ?? r.bandwidth / 1000) || 0)} kbps` })).sort((a, b) => parseInt(b.label) - parseInt(a.label))
            level = -1
            const at: any[] = mp.getTracksFor('audio') ?? []
            const labels = audioLabels(at.map((t) => ({ name: t.labels?.[0]?.text, lang: t.lang })))
            audio = labels.map((label, i) => ({ id: i, label }))
            audioSel = Math.max(0, at.findIndex((t) => t === mp.getCurrentTrackFor('audio')))
            applyAudioPref()
            applyQualityPref()
          } catch { /* optional extras */ }
        })
        mp.on('error', (e: any) => fail(`The stream stopped (${e?.error?.message ?? 'dash error'}).`))
        mp.initialize(el, blobUrl, false, resumeAt > 5 ? resumeAt : undefined)
        curSrc = { url: v.url, kind: 'dash', headers, converted: false }
        play()
        return
      }
    } catch (e) {
      if (my === token) fail(errText(e))
      return
    }
    // every address Koma serves sends CORS headers, so the frame can be grabbed for screenshots and the sound can be boosted
    el.crossOrigin = 'anonymous'
    el.src = v.local ? v.url : stream(v.url, headers)
    curSrc = { url: el.src, kind: 'file', headers: [], converted: false }
    el.load()
    play()
  }

  function teardownEngines() {
    clearInterval(healthTimer)
    clearTimeout(subRaf)
    thumbBroken = false // a new source gets its own try at previews
    releaseThumb()
    try { hls?.destroy() } catch { /* gone */ }
    try { dash?.destroy?.() } catch { /* gone */ }
    try { jassub?.destroy?.() } catch { /* gone */ }
    hls = dash = jassub = null
    if (blobUrl) { URL.revokeObjectURL(blobUrl); blobUrl = '' }
    if (el) { el.removeAttribute('src'); el.load() }
  }

  function play() { el?.play().catch(() => { /* blocked until the next interaction; the button still works */ }) }

  let remembered = false
  let fromSaved = false
  function fail(message: string) {
    if (fromSaved) {
      // the saved stream has gone stale: forget it and look the episode up again
      fromSaved = false
      forgetStreams(key)
      start(index)
      return
    }
    error = message
    buffering = false
    playing = false
  }

  // Resume point and AniList sync
  let watchedMarked = false
  async function saveResume() {
    if (!el || !key) return
    // the episode on screen, not the index: that has already moved on when the player switches episodes
    if (el.currentTime > 3) { touch('anime', ctx?.media?.id); record(ctx?.media, shown.name || `Episode ${shown.number}`, duration ? el.currentTime / duration : 0, { number: shown.number, url: shown.url }) }
    const t = el.currentTime
    try {
      if (ended || (duration > 60 && t / duration >= 0.97)) await api.resumeClear(key)
      else if (t > 5) await api.resumeSet(key, t)
    } catch { /* not worth interrupting playback for */ }
  }
  $effect(() => {
    const id = window.setInterval(() => { if (playing) saveResume() }, 5000)
    return () => clearInterval(id)
  })
  $effect(() => {
    // counts as watched once the ending credits start (or at 85%, whichever comes first, but never before 60%)
    if (!watchedMarked && duration > 60 && time >= Math.max(duration * 0.6, Math.min(duration * 0.85, endsAt))) {
      watchedMarked = true
      logPlayed(ctx?.media, number, duration / 60)
      markWatched(ctx, number)
    }
  })

  $effect(() => {
    // the last couple of seconds count as the end: time updates don't always land exactly on it
    const due = duration > 0 && time >= Math.min(duration - 2, (duration * playerPrefs.askScoreAt) / 100)
    if (ended || pipOpen || due) rating.wait = false
  })
  $effect(() => () => { rating.wait = false }) // closing the player asks straight away

  // ================= subtitles =================

  /** `want` is the viewer's remembered choice: 'off', a track label, or undefined for the default language. */
  function setupSubs(v: PVideo, want?: string, extra: { url: string; label: string }[] = []) {
    const ext: SubTrack[] = [
      ...(v.subtitles ?? []).map((s, i): SubTrack => ({ id: 'ext' + i, label: s.label || `Subtitles ${i + 1}`, kind: 'ext', url: s.url })),
      ...extra.map((s, i): SubTrack => ({ id: 'conv' + i, label: s.label, kind: 'ext', url: s.url, local: true })),
    ]
    tracks = [...tracks.filter((t) => t.kind === 'file'), ...ext]
    subId = 'off'
    embeddedWant = undefined
    if (want === 'off') return
    if (want !== undefined) {
      const hit = matchLabel(tracks.map((t) => t.label), want)
      if (hit >= 0) { selectSub(tracks[hit].id); return }
      // not in this stream's list: it may be one of the stream's own tracks, which show up later
      embeddedWant = want
    }
    // otherwise pick the preferred language when the stream offers it
    if (playerPrefs.subDefault) {
      const hit = ext.find((t) => labelMatches(t.label, playerPrefs.subLang)) ?? (ext.length === 1 ? ext[0] : undefined)
      if (hit) selectSub(hit.id)
    }
  }

  async function selectSub(id: string) {
    const my = ++subToken
    subId = id
    subAss = false
    if (id === sub2Id) clearSub2() // the same track can't be both, so the second one lets go
    subHtml = []
    cues = []
    clearTimeout(subRaf)
    try { await jassub?.destroy?.() } catch { /* gone */ }
    jassub = null
    if (el) for (const t of Array.from(el.textTracks)) if (t.mode === 'showing') t.mode = 'hidden'
    if (id === 'off') { if (hls) hls.subtitleTrack = -1; return }
    const t = tracks.find((x) => x.id === id)
    if (!t) return
    try {
      if (t.kind === 'hls') {
        hls.subtitleTrack = t.idx
        hls.subtitleDisplay = true
        const tt = await findTextTrack(my)
        if (!tt) {
          if (my === subToken) { toast('Couldn’t show those subtitles.', 'error', 4000); subId = 'off' }
          return
        }
        tt.mode = 'hidden'
        // read the cues here rather than from the browser, so the subtitle delay applies to them as well
        loopSubs(() => {
          const at = (el?.currentTime ?? 0) - subDelay
          return Array.from(tt.cues ?? []).filter((c: any) => c.startTime <= at && c.endTime > at).map((c: any) => cleanCueText(c.text))
        })
        return
      }
      const text = await subText(t)
      if (my !== subToken) return
      const fmt = sniffFormat(text, t.url ?? '')
      if (fmt === 'ass') {
        subAss = true
        clearSub2()
        const { default: JASSUB } = await import('jassub')
        if (my !== subToken || !el) return
        jassub = new JASSUB({ video: el, subContent: text, timeOffset: -subDelay, queryFonts: false } as any)
        await jassub.ready
      } else {
        cues = parseCues(text)
        if (cues.length === 0) throw new Error('no cues')
        loopSubs()
      }
    } catch (e) {
      if (my === subToken) { toast(`Couldn’t load those subtitles: ${errText(e)}`, 'error', 5000); subId = 'off' }
    }
  }

  /** hls.js adds its subtitle text track a moment after a track is picked, so look for it for a few seconds. */
  async function findTextTrack(my: number): Promise<TextTrack | undefined> {
    for (let i = 0; i < 30; i++) {
      if (my !== subToken) return undefined
      const tt = Array.from(el?.textTracks ?? []).find((x) => x.kind === 'subtitles' || x.kind === 'captions')
      if (tt) return tt
      await new Promise((r) => setTimeout(r, 100))
    }
    return undefined
  }

  /** The text of a subtitle track: read from the list when it was already loaded, otherwise fetched through Koma. */
  async function subText(t: SubTrack): Promise<string> {
    if (t.text != null) return t.text
    const local = t.local || videos[vIdx].local
    return (await (await fetch(local ? t.url! : stream(t.url!, videos[vIdx].headers))).text())
  }

  // the stream's own first timestamp in seconds, which hls.js takes off the video and first subtitle
  let hlsStart = 0

  /** Every cue of an HLS subtitle track, read segment by segment so it can be shown next to the first track. */
  async function hlsCues(t: SubTrack): Promise<Cue[]> {
    if (!t.url) return []
    const headers = videos[vIdx].headers
    const list = await (await fetch(stream(t.url, headers))).text()
    const parts = await Promise.all(hlsSubSegments(list, t.url).map(async (u) => {
      const txt = await (await fetch(stream(u, headers))).text()
      return shiftCues(parseCues(txt), vttTimestampOffset(txt, hlsStart))
    }))
    // a line that spans two segments is written in both: show it once
    const seen = new Set<string>()
    return parts.flat().filter((c) => { const k = `${c.start}|${c.end}|${c.html}`; if (seen.has(k)) return false; seen.add(k); return true }).sort((a, b) => a.start - b.start)
  }

  function clearSub2() {
    sub2Token++
    clearTimeout(subRaf2)
    sub2Id = 'off'
    subHtml2 = []
    cues2 = []
  }

  /** Picks the second subtitle. It can't be the first track, and styled (ASS) tracks never show as a second one. */
  async function selectSub2(id: string) {
    const my = ++sub2Token
    clearTimeout(subRaf2)
    subHtml2 = []
    cues2 = []
    sub2Id = id
    if (id === 'off') return
    if (subAss) { sub2Id = 'off'; toast('Styled subtitles stay single. Turn them off to use two.', 'info', 4000); return }
    const t = tracks.find((x) => x.id === id)
    if (!t || id === subId) { sub2Id = 'off'; return }
    try {
      const found = t.kind === 'hls' ? await hlsCues(t) : null
      if (found) {
        if (my === sub2Token) cues2 = found
      } else {
        const text = await subText(t)
        if (my !== sub2Token) return
        if (sniffFormat(text, t.url ?? '') === 'ass') {
          sub2Id = 'off'
          toast('That one is a styled (ASS) track, so it can only be the first subtitle.', 'info', 5000)
          return
        }
        cues2 = parseCues(text)
      }
      if (my !== sub2Token) return
      if (cues2.length === 0) throw new Error('no cues')
      loopSubs2()
    } catch (e) {
      if (my === sub2Token) { sub2Id = 'off'; toast(`Couldn’t load that second subtitle: ${errText(e)}`, 'error', 5000) }
    }
  }

  /** Keeps the second subtitle's lines in step with the picture, the same way the first one is. */
  function loopSubs2() {
    clearTimeout(subRaf2)
    const tick = () => {
      const a = el && cues2.length ? activeAt(cues2, el.currentTime - subDelay).map((c) => c.html) : []
      if (a.join('|') !== subHtml2.join('|')) subHtml2 = a
      subRaf2 = window.setTimeout(tick, 100)
    }
    tick()
  }

  /** The second subtitle from the viewer's remembered choice, if this stream has it. HLS tracks may only be listed later. */
  function applySub2Want(want: string | undefined) {
    sub2Pending = undefined
    if (want === undefined || want === 'off') return
    const cands = tracks.filter((t) => t.id !== subId)
    const hit = matchLabel(cands.map((t) => t.label), want)
    if (hit >= 0) selectSub2(cands[hit].id)
    else sub2Pending = want
  }

  /** A second-subtitle choice made by hand. Remembered for this show, except files picked for one episode. */
  function chooseSub2(id: string) {
    selectSub2(id)
    const t = tracks.find((x) => x.id === id)
    if (t?.kind === 'file') return
    rememberShow({ sub2: id === 'off' || !t ? 'off' : t.label })
  }

  /** A choice the viewer makes by hand. Remembered for this show, except files they picked for one episode. */
  function chooseSub(id: string) {
    selectSub(id)
    const t = tracks.find((x) => x.id === id)
    if (t?.kind === 'file') return
    rememberShow({ sub: id === 'off' || !t ? 'off' : t.label })
  }

  /** Keeps the subtitle lines in step with the picture, ten times a second. `source` gives the lines for "now". */
  function loopSubs(source?: () => string[]) {
    clearTimeout(subRaf)
    const tick = () => {
      const a = source ? source() : el && cues.length ? activeAt(cues, el.currentTime - subDelay).map((c) => c.html) : null
      if (a && a.join('|') !== subHtml.join('|')) subHtml = a
      subRaf = window.setTimeout(tick, 100)
    }
    tick()
  }

  function addSubFile(e: Event) {
    const f = (e.currentTarget as HTMLInputElement).files?.[0]
    if (!f) return
    f.text().then((text) => {
      const id = 'file' + Date.now()
      tracks = [...tracks, { id, label: f.name, kind: 'file', text }]
      selectSub(id)
    }).catch((err) => toast(errText(err), 'error'))
    ;(e.currentTarget as HTMLInputElement).value = ''
  }

  function nudgeDelay(d: number) {
    subDelay = Math.round((subDelay + d) * 10) / 10
    rememberShow({ subDelay })
    if (jassub) jassub.timeOffset = -subDelay
    say(`Subtitle delay ${subDelay >= 0 ? '+' : ''}${subDelay.toFixed(1)} s`)
  }

  // ================= controls =================

  function say(text: string) {
    osd = text
    clearTimeout(osdTimer)
    osdTimer = window.setTimeout(() => (osd = ''), 1100)
  }

  const toggle = () => { if (!el) return; if (el.paused || el.ended) { if (el.ended) el.currentTime = 0; play() } else el.pause() }
  function seekBy(d: number) {
    if (!el || !Number.isFinite(el.duration)) return
    el.currentTime = Math.min(el.duration, Math.max(0, el.currentTime + d))
    say(`${d > 0 ? '+' : ''}${d} s`)
  }
  function seekTo(t: number) { if (el && Number.isFinite(el.duration)) { el.currentTime = Math.min(el.duration, Math.max(0, t)); time = el.currentTime } }
  // playerPrefs is the only place volume and mute live. The <video> element is written from it, never read back.
  function applyAudio() {
    if (!el) return
    if (!boostGain && (playerPrefs.boost > 1 || playerPrefs.night)) {
      // 'wait' and 'skip' leave the pref alone and the sound untouched; only a browser refusal turns the feature off
      if (ensureGraph() === 'fail') {
        if (playerPrefs.boost > 1) { playerPrefs.boost = 1; toast('Couldn’t turn on the boost for this video.', 'error', 4000) }
        if (playerPrefs.night) { playerPrefs.night = false; toast('Night mode isn’t available for this video.', 'error', 4000) }
        savePlayerPrefs()
      }
    }
    if (boostGain) {
      // boost and night go through Web Audio: the element stays at full and the gain does the level and the mute
      el.volume = 1
      el.muted = false
      boostGain.gain.value = (playerPrefs.muted ? 0 : playerPrefs.volume) * playerPrefs.boost
      routeSound()
    } else {
      el.volume = playerPrefs.volume
      el.muted = playerPrefs.muted
    }
  }
  /** Whether this element's sound can go through Web Audio at all. Cross-origin sound without CORS would come out silent. */
  function canRoute(): boolean {
    return !!el && canRouteSound(el.crossOrigin, !!hls || !!dash)
  }
  /**
   * Builds the Web Audio chain once per video element, the first time boost or night mode needs it. 'wait' while the
   * audio context is still locked (it starts once the page gets a click), 'skip' when the sound can't be read,
   * 'fail' when the browser refuses. The element is only handed over once the context is running, so it is never silent.
   */
  function ensureGraph(): 'ok' | 'wait' | 'skip' | 'fail' {
    if (boostGain) return 'ok'
    if (!el || !canRoute()) return 'skip'
    try {
      if (!boostCtx) {
        const AC = window.AudioContext ?? (window as any).webkitAudioContext
        if (!AC) return 'fail'
        boostCtx = new AC()
      }
      const c = boostCtx!
      if (c.state !== 'running') {
        void c.resume().then(() => applyAudio()).catch(() => {})
        return 'wait'
      }
      const src = c.createMediaElementSource(el)
      const voice = c.createBiquadFilter()
      voice.type = 'peaking'; voice.frequency.value = NIGHT.voiceHz; voice.gain.value = NIGHT.voiceDb; voice.Q.value = NIGHT.voiceQ
      const comp = c.createDynamicsCompressor()
      comp.threshold.value = NIGHT.threshold; comp.knee.value = NIGHT.knee; comp.ratio.value = NIGHT.ratio
      comp.attack.value = NIGHT.attack; comp.release.value = NIGHT.release
      const makeup = c.createGain()
      makeup.gain.value = NIGHT.makeup
      boostGain = c.createGain()
      boostGain.connect(c.destination)
      graphNodes = { src, voice, comp, makeup }
      routeSound()
      return 'ok'
    } catch {
      return 'fail'
    }
  }
  /** Wires the chain: the video's sound through the night stages when night mode is on, then the boost gain, then the output. */
  function routeSound() {
    if (!boostGain || !graphNodes) return
    const { src, voice, comp, makeup } = graphNodes
    const byName: Record<NightNode, AudioNode> = { voice, comp, makeup }
    src.disconnect(); voice.disconnect(); comp.disconnect(); makeup.disconnect()
    let from: AudioNode = src
    for (const n of nightRoute(playerPrefs.night)) { from.connect(byName[n]); from = byName[n] }
    from.connect(boostGain)
  }
  /** The night mode switch in the settings menu. Turning it off puts the sound back exactly as it came. */
  function setNight(on: boolean) {
    playerPrefs.night = on
    savePlayerPrefs()
    if (on && !canRoute()) toast('Night mode can’t reach this stream’s sound, so it stays off for it.', 'info', 4000)
    applyAudio()
  }
  // If the engine decoded no audio bytes after a few seconds of playback, say so: it separates "this stream has no usable audio" from "output is muted outside the app".
  let audioTimer = 0
  function audioCheck() {
    clearTimeout(audioTimer)
    audioTimer = window.setTimeout(() => {
      const v = el as (HTMLVideoElement & { webkitAudioDecodedByteCount?: number }) | undefined
      if (!v || v.paused || v.ended || playerPrefs.muted || playerPrefs.volume === 0) return
      if (v.webkitAudioDecodedByteCount === 0 && v.currentTime > 2) toast('No audio is being decoded from this stream. Try another source or quality.', 'error')
    }, 3500)
  }
  function setVolume(v: number) {
    if (!el) return
    playerPrefs.volume = stepVolume(v, 0)
    playerPrefs.muted = playerPrefs.volume === 0
    applyAudio()
    savePlayerPrefs()
    say(`Volume ${Math.round(playerPrefs.volume * 100)}%`)
  }
  /** Keys and the wheel. Going up from mute brings the sound back at the level it was, plus the step. */
  function nudgeVolume(d: number) {
    if (!el) return
    const v = stepVolume(playerPrefs.volume, d)
    playerPrefs.volume = v
    playerPrefs.muted = v === 0 || (d < 0 && playerPrefs.muted)
    applyAudio()
    savePlayerPrefs()
    say(playerPrefs.muted ? 'Muted' : `Volume ${Math.round(v * 100)}%`)
  }
  function toggleMute() {
    if (!el) return
    playerPrefs.muted = !playerPrefs.muted
    if (!playerPrefs.muted && playerPrefs.volume === 0) playerPrefs.volume = 0.5
    applyAudio()
    savePlayerPrefs()
    say(playerPrefs.muted ? 'Muted' : `Volume ${Math.round(playerPrefs.volume * 100)}%`)
  }
  function setSpeed(s: number) {
    speed = Math.min(4, Math.max(0.25, Math.round(s * 100) / 100))
    if (el) el.playbackRate = speed
    playerPrefs.speed = speed
    savePlayerPrefs()
    say(`Speed ${speed}×`)
  }
  /** A single click waits a beat, so a double click can cancel it instead of pausing and then resuming. */
  function onPictureClick() {
    if (menu !== 'none') { menu = 'none'; return }
    if (playerPrefs.dblClick === 'none') { toggle(); return }
    clearTimeout(clickTimer)
    clickTimer = window.setTimeout(toggle, 220)
  }
  function onDblClick() {
    clearTimeout(clickTimer)
    if (playerPrefs.dblClick === 'fullscreen') toggleFullscreen()
    else if (playerPrefs.dblClick === 'play') toggle()
  }
  let fsTried = false
  // ---- sleep timer: pauses after a set time, or when the episode ends ----
  let sleepMode = $state<'off' | number | 'end'>('off')
  let sleepTimer: number | undefined
  function setSleep(m: 'off' | number | 'end') {
    clearTimeout(sleepTimer)
    sleepMode = m
    if (typeof m === 'number') {
      sleepTimer = window.setTimeout(() => { el?.pause(); sleepMode = 'off'; say('Sleep timer: paused') }, m * 60000)
      say(`Sleep timer ${m} min`)
    } else say(m === 'end' ? 'Stops after this episode' : 'Sleep timer off')
  }
  // ---- picture of the current frame, saved to Pictures-style folder inside Koma's downloads ----
  async function shot() {
    if (!el || !el.videoWidth) return
    try {
      const c = document.createElement('canvas')
      c.width = el.videoWidth; c.height = el.videoHeight
      c.getContext('2d')!.drawImage(el, 0, 0)
      const blob: Blob | null = await new Promise((r) => c.toBlob(r, 'image/png'))
      if (!blob) throw new Error('no image')
      const bytes = new Uint8Array(await blob.arrayBuffer())
      let bin = ''
      for (let i = 0; i < bytes.length; i += 0x8000) bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000))
      const path = await api.saveScreenshot(`${ctx?.title ?? 'Koma'} ${clock(time)}`, btoa(bin))
      toast(`Saved a screenshot: ${path}`, 'info', 4000)
    } catch (e) { toast(`This stream doesn't allow screenshots (${errText(e)})`, 'error', 4000) }
  }
  async function toggleFullscreen() {
    try {
      if (document.fullscreenElement) await document.exitFullscreen()
      else await root?.requestFullscreen()
    } catch { /* the window refused; stay as is */ }
  }
  // ---- Koma's own picture in picture: a small always-on-top window that plays the same stream
  let curSrc: { url: string; kind: 'hls' | 'dash' | 'file'; headers: [string, string][]; converted: boolean } | null = null
  let pipOpen = $state(false)
  let castOpen = $state(false)

  // ---- watch together ----
  let partyOpen = $state(false)
  /** This viewer's own shift, for copies that are cut differently. */
  let partyOffset = $state(0)
  let partyElsewhere = $state('')
  /** What the room last said (or was told), and when. */
  let room: { paused: boolean; at: number; heard: number } | null = null
  /** False while a video is being opened, so its own start and resume jump aren't sent to the room. */
  let partyReady = false

  const beat = (kind: Beat['kind'] = 'state'): Beat => ({ kind, paused: el?.paused ?? true, at: (el?.currentTime ?? 0) - partyOffset, show: ctx.title, ep: number })

  /** This player changed: tell the room, unless it is only doing what the room said. */
  function partyTell(always = false) {
    if (!el || party.status !== 'on' || !partyReady || castOpen || pipOpen || ended) return
    const b = beat()
    if (!always && !isNews(room, b.paused, b.at, Date.now())) return
    room = { paused: b.paused, at: b.at, heard: Date.now() }
    sendBeat(b)
  }

  /** Puts this player where the room is. */
  function partyFollow() {
    if (!el || !room || !partyReady || castOpen || pipOpen) return
    const to = expectedAt(room, Date.now()) + partyOffset
    if (Math.abs(el.currentTime - to) > (room.paused ? 0.3 : DRIFT)) seekTo(to)
    if (room.paused && !el.paused) el.pause()
    else if (!room.paused && el.paused && !ended) play()
  }

  function partyHear(b: Beat) {
    if (b.kind === 'hello') { if (party.host) partyTell(true); return }
    const same = b.show === ctx.title && b.ep === number
    partyElsewhere = same ? '' : `${b.show}, episode ${b.ep}`
    if (!same) return
    room = { paused: b.paused, at: b.at, heard: Date.now() }
    partyFollow()
  }

  /** The video can play: join where the room is, or (the host, on a new episode) lead the room here. */
  function partyArrive() {
    if (partyReady) return
    partyReady = true
    if (party.status !== 'on') return
    if (room && !partyElsewhere) partyFollow()
    else if (party.host) partyTell(true)
    else sendBeat(beat('hello'))
  }

  $effect(() => {
    onBeat(partyHear)
    // the host repeats where it is, so anyone who drifted or missed a message catches up
    const tick = setInterval(() => { if (party.host && party.peers > 1 && !partyElsewhere) partyTell(true) }, 5000)
    return () => { clearInterval(tick); onBeat(null) }
  })
  $effect(() => { partyOffset; untrack(partyFollow) })
  $effect(() => { if (party.status === 'off') { room = null; partyElsewhere = '' } })
  // a new episode is a new place: what the room said about the last one no longer applies
  $effect(() => { chapter; room = null; partyElsewhere = '' })

  let castSaved = 0

  function openCast() {
    if (!el || !curSrc || loading || el.readyState < 1) { toast('The video is still loading. Try casting again in a moment.', 'info', 3500); return }
    menu = 'none'
    cancelUpNext()
    castOpen = true
    el.pause()
  }

  /** The video on screen, described for the casting server. */
  async function castSource() {
    if (!el || !curSrc) throw new Error('The video is still loading.')
    const bases = { local: media('x', 'klocal').slice(0, -1), trans: media('x', 'ktrans').slice(0, -1), stream: media('x', 'kstream').slice(0, -1) }
    const video = castVideo(curSrc.url, curSrc.converted, videos[vIdx], bases)
    return { ...video, title: `${ctx.title} · ${chapter?.name ?? ''}`, position: el.currentTime, subtitles: await castSubs() }
  }

  /** The chosen subtitle track as WebVTT, or nothing. */
  async function castSubs(): Promise<string | null> {
    const t = tracks.find((x) => x.id === subId)
    if (!t) return null
    try {
      if (t.kind === 'hls') return toVtt(await hlsCues(t), subDelay)
      const text = await subText(t)
      return toVtt(sniffFormat(text, t.url ?? '') === 'ass' ? assCues(text) : parseCues(text), subDelay)
    } catch {
      toast('Couldn’t send the subtitles to the other screen.', 'error', 4000)
      return null
    }
  }

  /** How far the other screen is. Kept here so the resume point and watched mark follow it. */
  function castProgress(at: number) {
    if (at < 5 || Math.abs(at - castSaved) < 15) return
    castSaved = at
    seekTo(at)
    saveResume()
  }

  function closeCast(at: number, finished: boolean) {
    castOpen = false
    castSaved = 0
    if (finished && duration && at > duration * 0.85) { seekTo(duration - 0.5); onEnded() }
    else if (at > 5) { seekTo(at); saveResume() }
  }
  let pipOffs: (() => void)[] = []
  async function pip() {
    if (pipOpen) { await emit('pip-close', {}); return }
    if (!el || !curSrc) { toast('The video is still loading. Try the mini player again in a moment.', 'info', 3500); return }
    const src = curSrc
    const at = el.currentTime
    const wasPaused = el.paused
    try {
      const ready = new Promise<void>((res, rej) => {
        listen('pip-ready', () => res()).then((f) => pipOffs.push(f))
        setTimeout(() => rej(new Error('The mini player window didn’t start')), 10000)
      })
      pipOffs.push(await listen<{ time: number; ended: boolean; back: boolean; sub?: string; volume?: number }>('pip-closed', (e) => {
        pipOpen = false
        invoke('pip_close').catch(() => {})
        pipOffs.forEach((f) => f()); pipOffs = []
        if (!el) return
        if (e.payload.sub !== undefined && e.payload.sub !== subId) chooseSub(e.payload.sub) // keep the track picked in the mini player
        if (typeof e.payload.volume === 'number' && e.payload.volume !== (playerPrefs.muted ? 0 : playerPrefs.volume)) setVolume(e.payload.volume)
        if (e.payload.ended && duration) { seekTo(duration - 0.5); onEnded() } // finished in the mini player: same as finishing here
        else if (!e.payload.back) { seekTo(e.payload.time); onclose() } // closed the mini player: done watching, keep the position
        else { seekTo(e.payload.time); play() }
      }))
      await invoke('pip_open')
      await ready
      await emit('pip-init', { ...src, tracks: $state.snapshot(tracks), subId, subDelay, subStyle, subBg: playerPrefs.subBg, subLocal: !!videos[vIdx]?.local, time: at, paused: wasPaused, title: `${ctx.title} · ${chapter?.name ?? ''}`, rate: speed, volume: playerPrefs.muted ? 0 : playerPrefs.volume, arrow: playerPrefs.arrowSeconds, skip: playerPrefs.skipSeconds })
      el.pause()
      pipOpen = true
    } catch (e) {
      pipOffs.forEach((f) => f()); pipOffs = []
      toast(errText(e), 'error', 5000)
    }
  }
  function setLevel(id: number) {
    level = id
    try {
      if (hls) hls.currentLevel = id
      else if (dash) {
        dash.updateSettings({ streaming: { abr: { autoSwitchBitrate: { video: id === -1 } } } })
        if (id !== -1) dash.setRepresentationForTypeByIndex?.('video', id)
      }
    } catch { /* keep playing at what we have */ }
    rememberShow({ quality: id === -1 ? 'Auto' : (levels.find((l) => l.id === id)?.label ?? 'Auto') })
  }
  function setAudio(i: number) {
    audioSel = i
    try {
      if (hls) hls.audioTrack = i
      else if (dash) dash.setCurrentTrack(dash.getTracksFor('audio')[i])
    } catch { /* keep the current track */ }
    const label = audio.find((a) => a.id === i)?.label
    if (label) rememberShow({ audio: label })
  }
  /** Picks the picture size this show had last time, if this stream has it; otherwise Auto. */
  function applyQualityPref() {
    const want = showPrefs().quality
    if (!want || levels.length === 0) return
    if (want === 'Auto') { if (level !== -1) setLevel(-1); return }
    const hit = matchLabel(levels.map((l) => l.label), want)
    if (hit >= 0 && levels[hit].id !== level) setLevel(levels[hit].id)
  }
  /** Picks the audio language this show had last time, if this stream has it. */
  function applyAudioPref() {
    const hit = pickAudio(audio.map((a) => a.label), showPrefs().audio)
    if (hit >= 0 && audio[hit].id !== audioSel) setAudio(audio[hit].id)
  }
  function switchSource(i: number) {
    if (i === vIdx) return
    vIdx = i
    remembered = false
    retryAttach()
  }
  /** Starts the same episode again from where it was, keeping the subtitle choice the viewer is watching with. */
  function retryAttach() {
    if (el && el.readyState > 0 && el.currentTime > 0) resumeAt = el.currentTime
    subWant = currentSubLabel()
    sub2Want = currentSub2Label()
    const my = ++token
    attach(my)
  }
  function skip() {
    const s = activeSkip
    if (s) { seekTo(s.end); say(skipLabel(s)) } else { seekBy(85) }
  }
  // Next (d = -1) goes to nextIdx, which passes over filler when that's on. Previous always steps back one.
  const go = (d: number) => { const n = d === -1 ? nextIdx : index + d; if (n >= 0 && n < chapters.length) { advanced = d === -1; index = n } }

  // Shortly before the episode ends (or its ending credits begin, when the source or AniSkip knows when), line up
  // the next one so it is ready the moment this one finishes.
  const WARM_LEAD = 60
  let warmedFor = -2
  const endsAt = $derived.by(() => {
    const ed = skips.filter((x) => (x.kind === 'ed' || x.kind === 'mixed-ed') && x.start > duration * 0.5).map((x) => x.start)
    return ed.length ? Math.min(...ed) : duration
  })
  $effect(() => {
    if (!duration || player.local || nextIdx < 0 || warmedFor === index) return
    // also whenever the ending's skip button is up, in case the ending time wasn't known beforehand
    const inEnding = !!activeSkip && /ed/.test(activeSkip.kind)
    if (inEnding || time >= Math.max(60, endsAt - WARM_LEAD)) { warmedFor = index; warmNext(ctx, nextIdx) }
  })

  function cancelUpNext() { clearInterval(upNextTimer); upNextTimer = undefined; upNext = null }
  /** The "Next episode in N" countdown. Only starts when the viewer has turned autoplay on. */
  const UP_NEXT_FROM = 8
  function startUpNext() {
    cancelUpNext()
    upNext = UP_NEXT_FROM
    upNextTimer = window.setInterval(() => {
      const s = countdownStep(upNext)
      upNext = s.next
      if (s.fire) { cancelUpNext(); go(-1) }
    }, 1000)
  }
  async function onEnded() {
    ended = true
    playing = false
    keepAwake(false)
    await saveResume()
    if (sleepMode === 'end') { sleepMode = 'off'; return }
    if (!hasNext) return
    let auto = false
    try { auto = (await api.settingGet('autoplay_next')) === '1' } catch { /* off */ }
    if (auto) startUpNext()
  }
  let nextDismissed = $state(false)
  const nextCard = $derived(
    hasNext && !ended && !error && !!duration && !nextDismissed &&
    ((!!activeSkip && /ed/.test(activeSkip.kind)) || duration - time <= 20),
  )
  $effect(() => { index; nextDismissed = false })


  // ================= skip times =================
  // Sources, in order: what the stream's own source reports, the online databases (AniSkip), and an estimate
  // from earlier episodes of the same show. A manual 85 second skip is always there as the last resort.

  const group = (k: string) => (/ed/.test(k) ? 'ed' : k === 'recap' ? 'recap' : 'op')
  const memKey = () => `koma.skipmem.${ctx.media?.id ?? ctx.title}`
  function merge(extra: Seg[]) {
    const have = new Set(skips.map((x) => group(x.kind)))
    const add = extra.filter((x) => x.end > x.start && !have.has(group(x.kind)))
    if (add.length) skips = [...skips, ...add].sort((a, b) => a.start - b.start)
  }
  function applySourceSkips() {
    merge((videos[vIdx]?.skips ?? []).map((x) => ({ ...x })))
  }
  async function loadOnlineSkips(my: number) {
    if (!player.local) {
      try {
        const online = await api.skipTimes(ctx.media?.id ?? 0, ctx.malId, number, duration)
        if (my === token) merge(online)
      } catch { /* offline or unknown title; the estimate below still applies */ }
    }
    if (my !== token) return
    remember()
    estimate()
  }
  /** Keeps where this show's opening and ending sat, so later episodes without data can be guessed. */
  function remember() {
    const real = skips.filter((x) => !x.est)
    const op = real.find((x) => group(x.kind) === 'op')
    const ed = real.find((x) => group(x.kind) === 'ed')
    if (!op && !ed) return
    try {
      const old = JSON.parse(localStorage.getItem(memKey()) ?? '{}')
      if (op) old.op = { start: op.start, len: op.end - op.start }
      if (ed) old.ed = { fromEnd: duration - ed.start, len: ed.end - ed.start }
      localStorage.setItem(memKey(), JSON.stringify(old))
    } catch { /* storage full or blocked */ }
  }
  function estimate() {
    try {
      const m = JSON.parse(localStorage.getItem(memKey()) ?? '{}')
      const guess: Seg[] = []
      if (m.op) guess.push({ kind: 'op', start: m.op.start, end: m.op.start + m.op.len, est: true })
      if (m.ed && duration > m.ed.fromEnd) guess.push({ kind: 'ed', start: duration - m.ed.fromEnd, end: Math.min(duration, duration - m.ed.fromEnd + m.ed.len), est: true })
      merge(guess)
    } catch { /* nothing remembered */ }
  }

  // ================= chrome visibility =================

  function wake() {
    chrome = true
    clearTimeout(chromeTimer)
    chromeTimer = window.setTimeout(() => { if (playing && menu === 'none' && hoverAt === null && !seeking) chrome = false }, playerPrefs.hideDelay * 1000)
  }
  $effect(() => { if (!playing || menu !== 'none') { chrome = true; clearTimeout(chromeTimer) } else wake() })

  // ================= video events =================

  function onTime() {
    if (!el || seeking) return
    time = el.currentTime
    duration = Number.isFinite(el.duration) ? el.duration : 0
    const b = el.buffered
    let end = 0
    for (let i = 0; i < b.length; i++) if (b.start(i) <= el.currentTime + 0.5 && b.end(i) > end) end = b.end(i)
    bufferedTo = end
    // skip an opening on its own when asked to
    if (activeSkip && autoSkip && !activeSkip.est && /op|recap/.test(activeSkip.kind) && !skippedAuto.has(activeSkip.start)) {
      skippedAuto.add(activeSkip.start)
      skip()
    }
    if (skipLoad) leaveOut()
  }
  let skipLoad = false
  /** With "never load openings and endings" on: hold the download back before a known segment, and jump over it on arrival. */
  function leaveOut() {
    if (!el || !duration) return
    let limit = 120
    for (const s of skips) {
      if (s.est || group(s.kind) === 'recap') continue
      if (time < s.start) limit = Math.min(limit, s.start - time)
      else if (time >= s.start - 0.2 && time < s.end - 1) {
        seekTo(s.end >= duration - 3 ? duration - 0.1 : s.end)
        say(group(s.kind) === 'ed' ? 'Skipped the ending' : 'Skipped the opening')
        return
      }
    }
    if (hls) hls.config.maxBufferLength = Math.max(6, limit)
  }
  let autoSkip = false
  const skippedAuto = new Set<number>()
  $effect(() => { api.settingGet('auto_skip').then((v) => (autoSkip = v === '1')).catch(() => {}) })

  function onMeta() {
    if (!el) return
    duration = Number.isFinite(el.duration) ? el.duration : 0
    // remembered so the next episode's openings can be looked up before its stream starts
    if (duration > 0) rememberShow({ len: Math.round(duration) })
    el.playbackRate = speed
    // direct files and DASH start from the saved point here; HLS was told where to start
    if (!hls && resumeAt > 5 && el.currentTime < 1 && duration > resumeAt + 10) el.currentTime = resumeAt
    // online skip databases match on the episode's length, so ask once it is known
    if (duration > 0 && !skipsRequested) { skipsRequested = true; loadOnlineSkips(token) }
  }

  /** A direct file that stops coming can hang without an error. After a while, reconnect from where it stopped. */
  function armStall() {
    if (stallTimer || !el || curSrc?.kind !== 'file') return // HLS and DASH recover on their own
    stallTimer = window.setTimeout(() => {
      stallTimer = undefined
      if (!el || !buffering || !shouldReconnect(STALL_MS, stallRetries, el.paused)) return
      stallRetries++
      say('Connection stalled. Reconnecting…')
      retryAttach()
    }, STALL_MS)
  }
  function disarmStall() {
    clearTimeout(stallTimer)
    stallTimer = undefined
  }
  /** Offers to ignore the saved position for a little while after playback starts from it. */
  function offerStartOver() {
    if (!offerAt) return
    startOverAt = offerAt
    offerAt = 0
    clearTimeout(startOverTimer)
    startOverTimer = window.setTimeout(() => (startOverAt = null), 12000)
  }
  function startOver() {
    clearTimeout(startOverTimer)
    startOverAt = null
    resumeAt = 0
    api.resumeClear(key).catch(() => {})
    seekTo(0)
    say('Starting from the beginning')
  }

  function onError() {
    if (!el?.error) return
    const c = el.error.code
    const why = c === 4 ? 'This stream’s format can’t be played here.' : c === 3 ? 'The video couldn’t be decoded.' : c === 2 ? 'The network dropped the stream.' : 'The stream couldn’t be loaded.'
    fail(why)
  }

  // ================= seek bar =================

  let bar: HTMLDivElement | undefined = $state()
  const frac = (e: PointerEvent) => { const r = bar!.getBoundingClientRect(); return Math.min(1, Math.max(0, (e.clientX - r.left) / r.width)) }
  function barDown(e: PointerEvent) {
    if (!duration) return
    bar!.setPointerCapture(e.pointerId)
    seeking = true
    time = frac(e) * duration
  }
  function barMove(e: PointerEvent) {
    if (!duration) return
    hoverAt = frac(e) * duration
    if (seeking) time = hoverAt
    thumbSet(hoverAt)
  }
  function barLeave() {
    hoverAt = null
    wake() // the controls stay up while the pointer is on the bar, so their countdown starts again now
    // keep the preview reader a few seconds in case the pointer comes straight back, then let it go
    clearTimeout(thumbIdle)
    thumbIdle = window.setTimeout(releaseThumb, 5000)
  }
  // a drag that the system cancels must not leave the clock frozen
  function barCancel() { seeking = false }

  // ================= seek bar previews =================
  // A second, muted element reads the same video: direct files at the same address, HLS streams at their smallest
  // quality. DASH and anything the browser refuses are skipped without a message. Frames are drawn only while the pointer is over the bar, so playback
  // keeps its own connection and decoder.
  const THUMB_W = 160
  let thumbVid: HTMLVideoElement | null = null
  let thumbHls: any = null
  let thumbCv = $state<HTMLCanvasElement | undefined>()
  let thumbOn = $state(false)
  let thumbBroken = false
  let thumbWant = -1
  let thumbIdle = 0
  function thumbDraw() {
    if (!thumbVid || !thumbCv || thumbVid.readyState < 2 || !thumbVid.videoWidth) return
    if (thumbCv.width !== THUMB_W) { thumbCv.width = THUMB_W; thumbCv.height = Math.round((THUMB_W * thumbVid.videoHeight) / thumbVid.videoWidth) || 90 }
    thumbCv.getContext('2d')?.drawImage(thumbVid, 0, 0, thumbCv.width, thumbCv.height)
  }
  function thumbSeek() {
    if (!thumbVid || thumbVid.readyState < 1 || Math.abs(thumbWant - thumbVid.currentTime) < 1) return
    // a stream has to download each spot, so let one arrive before asking for the next
    if (thumbHls && thumbVid.seeking) return
    thumbVid.currentTime = thumbWant
  }
  function thumbSet(t: number) {
    clearTimeout(thumbIdle)
    if (!curSrc || curSrc.kind === 'dash' || !el || thumbBroken) { thumbOn = false; return }
    if (!thumbVid) {
      const v = document.createElement('video')
      v.muted = true
      v.preload = 'auto'
      v.crossOrigin = 'anonymous'
      v.addEventListener('loadedmetadata', () => { thumbOn = true; thumbSeek() })
      v.addEventListener('seeked', () => { thumbDraw(); thumbSeek() })
      v.addEventListener('error', () => { thumbBroken = true; releaseThumb() })
      thumbVid = v
      if (curSrc.kind === 'hls') thumbStream(v, curSrc, t)
      else v.src = el.src
    }
    thumbWant = t
    thumbSeek()
  }
  async function thumbStream(v: HTMLVideoElement, src: { url: string; headers: any; converted: boolean }, at: number) {
    const { default: Hls } = await import('hls.js')
    if (thumbVid !== v) return // closed or switched while loading
    const h = new Hls({ startPosition: at, autoStartLoad: false, maxBufferLength: 1, maxMaxBufferLength: 2, backBufferLength: 0, loader: (src.converted ? Hls.DefaultConfig.loader : proxiedLoader(Hls, src.headers)) as any })
    thumbHls = h
    h.on(Hls.Events.MANIFEST_PARSED, () => {
      let low = 0
      h.levels.forEach((l: any, i: number) => { if ((l.bitrate || 0) < (h.levels[low].bitrate || 0)) low = i })
      h.currentLevel = low
      h.startLoad(thumbWant >= 0 ? thumbWant : at)
    })
    h.on(Hls.Events.ERROR, (_e: unknown, d: any) => { if (d.fatal && thumbHls === h) { thumbBroken = true; releaseThumb() } })
    h.loadSource(src.url)
    h.attachMedia(v)
  }
  function releaseThumb() {
    clearTimeout(thumbIdle)
    try { thumbHls?.destroy() } catch { /* gone */ }
    thumbHls = null
    if (thumbVid) { thumbVid.removeAttribute('src'); thumbVid.load(); thumbVid = null }
    thumbOn = false
    thumbWant = -1
  }
  // redraw the last frame when the preview box appears, since the frame may have arrived before it was on screen
  $effect(() => { if (thumbCv) untrack(thumbDraw) })

  // ================= keep the screen awake =================
  // While a video plays the screen should not dim or lock. The system drops the lock when the window is hidden,
  // so it is asked for again when the window comes back. Where the browser has no wake lock, nothing happens.
  let wakeLock: any = null
  async function keepAwake(on: boolean) {
    try {
      if (on && !wakeLock && playing && document.visibilityState === 'visible') {
        const w = await (navigator as any).wakeLock?.request('screen')
        if (!w) return
        if (!playing) { w.release().catch(() => {}); return }
        wakeLock = w
        w.addEventListener?.('release', () => { if (wakeLock === w) wakeLock = null })
      } else if (!on && wakeLock) {
        const w = wakeLock
        wakeLock = null
        await w.release()
      }
    } catch { /* not supported here, or refused */ }
  }
  function barUp(e: PointerEvent) {
    if (!seeking) return
    seeking = false
    seekTo(frac(e) * duration)
  }

  // ================= keyboard =================

  function onKey(e: KeyboardEvent) {
    if (pipOpen || castOpen) return // the app is in front, or the cast panel: keys belong to it
    const t = e.target as HTMLElement | null
    // text fields keep every key; a focused slider keeps only the keys that move it
    const slider = t instanceof HTMLInputElement && t.type === 'range'
    if (slider && /^(Arrow|Home|End|Page)/.test(e.key)) return
    if (!slider && t && (t.tagName === 'INPUT' || t.tagName === 'TEXTAREA')) return
    const id = actionFor('player', e)
    if (!id) return
    // a few keys only mean something in some states; otherwise they keep their normal job
    if (id === 'p-skip-intro' && e.key === 'Tab' && !activeSkip) return
    if ((id === 'p-frame-fwd' || id === 'p-frame-back') && !el?.paused) return
    e.preventDefault(); e.stopPropagation()
    run(id)
  }

  /** Every player command, from a key press or the right-click menu. */
  function run(id: string) {
    if (castOpen) return
    wake()
    switch (id) {
      case 'p-close':
        if (menu !== 'none') menu = 'none'
        else if (document.fullscreenElement) document.exitFullscreen()
        else onclose()
        break
      case 'p-toggle': toggle(); break
      case 'p-seek-fwd': seekBy(playerPrefs.arrowSeconds); break
      case 'p-seek-back': seekBy(-playerPrefs.arrowSeconds); break
      case 'p-seek-fwd-big': seekBy(30); break
      case 'p-seek-back-big': seekBy(-30); break
      case 'p-skip-fwd': seekBy(playerPrefs.skipSeconds); break
      case 'p-skip-back': seekBy(-playerPrefs.skipSeconds); break
      case 'p-shot': shot(); break
      case 'p-vol-up': nudgeVolume(0.05); break
      case 'p-vol-down': nudgeVolume(-0.05); break
      case 'p-mute': toggleMute(); break
      case 'p-fullscreen': toggleFullscreen(); break
      case 'p-pip': pip(); break
      case 'p-subs': chooseSub(subId === 'off' ? (tracks[0]?.id ?? 'off') : 'off'); say(subId === 'off' ? 'Subtitles off' : 'Subtitles on'); break
      case 'p-speed-up': setSpeed(speed + 0.25); break
      case 'p-speed-down': setSpeed(speed - 0.25); break
      case 'p-speed-reset': setSpeed(1); break
      case 'p-frame-fwd': seekBy(1 / 24); break
      case 'p-frame-back': seekBy(-1 / 24); break
      case 'p-next': if (hasNext) go(-1); break
      case 'p-prev': if (hasPrev) go(1); break
      case 'p-skip-intro': skip(); break
      case 'p-sub-earlier': nudgeDelay(-0.1); break
      case 'p-sub-later': nudgeDelay(0.1); break
      case 'p-episodes': menu = menu === 'episodes' ? 'none' : 'episodes'; break
      case 'p-menu-subs': menu = menu === 'subs' ? 'none' : 'subs'; break
      case 'p-menu-settings': menu = menu === 'settings' ? 'none' : 'settings'; break
      case 'p-help': menu = menu === 'help' ? 'none' : 'help'; break
      case 'p-start': seekTo(0); break
      case 'p-end': seekTo(duration - 1); break
      default:
        if (id.startsWith('p-pct') && duration) seekTo((Number(id.slice(5)) / 10) * duration)
    }
  }

  function onWheel(e: WheelEvent) {
    if ((e.target as HTMLElement).closest('.menu')) return
    if (playerPrefs.wheel === 'none') return
    e.preventDefault()
    if (playerPrefs.wheel === 'seek') seekBy(e.deltaY < 0 ? playerPrefs.arrowSeconds : -playerPrefs.arrowSeconds)
    else nudgeVolume(e.deltaY < 0 ? 0.05 : -0.05)
  }

  // ================= lifecycle =================

  $effect(() => {
    if (!el) return
    // read the saved volume once; reading it reactively would run this effect's cleanup (and stop the video) on every change
    untrack(applyAudio)
    root?.focus()
    const fs = () => (fullscreen = !!document.fullscreenElement)
    document.addEventListener('fullscreenchange', fs)
    // the system drops the screen lock when the window is hidden; take it again when it comes back, if still playing
    const vis = () => { if (document.visibilityState === 'visible' && playing) keepAwake(true) }
    document.addEventListener('visibilitychange', vis)
    const cmd = (e: Event) => run((e as CustomEvent<string>).detail)
    window.addEventListener('koma-player', cmd)
    return () => {
      document.removeEventListener('fullscreenchange', fs)
      document.removeEventListener('visibilitychange', vis)
      window.removeEventListener('koma-player', cmd)
      keepAwake(false)
      releaseThumb()
      if (document.fullscreenElement) document.exitFullscreen().catch(() => {})
      if (pipOpen) emit('pip-close', {})
      saveResume()
      teardown()
      token++
      clearTimeout(sleepTimer); clearTimeout(chromeTimer); clearTimeout(osdTimer); clearTimeout(clickTimer)
      clearTimeout(stallTimer); clearTimeout(startOverTimer); cancelUpNext()
      pipOffs.forEach((f) => f()); pipOffs = []
      if ('mediaSession' in navigator) {
        navigator.mediaSession.metadata = null
        for (const a of ['play', 'pause', 'seekbackward', 'seekforward', 'nexttrack', 'previoustrack'] as const) navigator.mediaSession.setActionHandler(a, null)
      }
      boostCtx?.close().catch(() => {})
      boostCtx = null; boostGain = null; graphNodes = null
      clearSub2()
    }
  })

  // filler and recap labels for this show, when it has a MyAnimeList id (downloads and local files have none)
  $effect(() => {
    const id = player.local ? null : ctx.malId
    if (!id) { fillers = []; return }
    loadFillers(id).then((f) => { if (ctx.malId === id) fillers = f })
  })

  $effect(() => { player.pip = pipOpen })

  $effect(() => {
    if (!('mediaSession' in navigator)) return
    navigator.mediaSession.metadata = new MediaMetadata({
      title: chapter?.name ?? '', artist: ctx.title, album: 'Koma',
      artwork: ctx.cover ? [{ src: api.img(ctx.cover), sizes: '460x650', type: 'image/jpeg' }] : [],
    })
    const h = navigator.mediaSession
    h.setActionHandler('play', () => { if (!castOpen) play() })
    h.setActionHandler('pause', () => el?.pause())
    h.setActionHandler('seekbackward', () => { if (!castOpen) seekBy(-playerPrefs.skipSeconds) })
    h.setActionHandler('seekforward', () => { if (!castOpen) seekBy(playerPrefs.skipSeconds) })
    h.setActionHandler('nexttrack', hasNext ? () => { if (!castOpen) go(-1) } : null)
    h.setActionHandler('previoustrack', hasPrev ? () => { if (!castOpen) go(1) } : null)
  })

  const picture = $derived(
    playerPrefs.brightness === 100 && playerPrefs.contrast === 100 && playerPrefs.saturation === 100
      ? 'none' : `brightness(${playerPrefs.brightness}%) contrast(${playerPrefs.contrast}%) saturate(${playerPrefs.saturation}%)`,
  )
  const pct = (t: number) => (duration ? `${Math.min(100, Math.max(0, (t / duration) * 100))}%` : '0%')
  const subStyle = $derived(
    `--sub-size: ${playerPrefs.subSize / 100}; --sub-lift: ${playerPrefs.subLift}%; --sub-font: ${SUB_FONTS[playerPrefs.subFont]}; --sub-color: ${playerPrefs.subColor}; --sub-weight: ${playerPrefs.subWeight}; --sub-box: oklch(0 0 0 / ${playerPrefs.subBoxOpacity / 100});`,
  )
</script>

<svelte:window onkeydown={onKey} />

<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_static_element_interactions -->
<div class="player" class:idle={!chrome && playing && menu === 'none'} class:fs={fullscreen} class:away={pipOpen} bind:this={root} tabindex="-1"
  role="dialog" aria-label="Player" aria-modal="true" onmousemove={wake} onwheel={onWheel} style={subStyle} style:--fit={playerPrefs.fit}>
  <!-- svelte-ignore a11y_media_has_caption -->
  <video bind:this={el} playsinline preload="auto"
    ontimeupdate={onTime} onloadedmetadata={onMeta} onprogress={onTime} onerror={onError}
    onplay={() => { if (castOpen) { el?.pause(); return } partyTell(); playing = true; ended = false; cancelUpNext(); touch('anime', ctx?.media?.id); if (!fsTried && playerPrefs.autoFullscreen) { fsTried = true; toggleFullscreen() } }} onpause={() => { partyTell(); playing = false; saveResume(); keepAwake(false) }}
    onplaying={() => { partyArrive(); buffering = false; playing = true; fromSaved = false; disarmStall(); offerStartOver(); applyAudio(); audioCheck(); keepAwake(true); if (!remembered) { remembered = true; rememberStream(key, videos, vIdx, via) } }} onwaiting={() => { buffering = true; armStall() }} oncanplay={() => { buffering = false; disarmStall() }}
    onseeked={() => { onTime(); partyTell() }} onended={onEnded} ondurationchange={onMeta}
    style:filter={picture}
    onclick={onPictureClick} ondblclick={onDblClick}></video>

  <div class="subs" class:lifted={chrome || !playing} data-bg={playerPrefs.subBg} aria-live="off">
    {#each subHtml as h}<p>{@html h}</p>{/each}
  </div>
  {#if subHtml2.length}
    <div class="subs top" data-bg={playerPrefs.subBg} aria-live="off">
      {#each subHtml2 as h}<p>{@html h}</p>{/each}
    </div>
  {/if}

  {#if osd}<div class="osd" role="status">{osd}</div>{/if}

  {#if loading || (buffering && !error)}
    <div class="spin" aria-label="Loading"><span></span></div>
    {#if swarm}<div class="swarm">{swarm}</div>{/if}
  {/if}

  {#if error}
    <div class="fail">
      <Icon name="alert" size={30} />
      <p class="selectable">{error}</p>
      <div class="row">
        <button class="btn" onclick={retryAttach}><Icon name="refresh" size={16} /> Try again</button>
        {#if videos.length > 1}
          <button class="btn" onclick={() => switchSource((vIdx + 1) % videos.length)}>Try another source ({videos[(vIdx + 1) % videos.length].quality || 'next'})</button>
        {/if}
        {#if data.mpv && videos.length}
          <button class="btn" onclick={() => { playExternal({ ...ctx, index }, videos[vIdx]); onclose() }}><Icon name="external" size={16} /> Open in mpv</button>
        {/if}
      </div>
    </div>
  {/if}

  {#if ended && !upNext && !error}
    <div class="end">
      <button class="btn" onclick={() => { cancelUpNext(); seekTo(0); play() }}><Icon name="replay" size={16} /> Watch again</button>
      {#if hasNext}<button class="btn primary" onclick={() => go(-1)}>Next episode <Icon name="forward" size={16} /></button>{/if}
    </div>
  {/if}

  {#if nextCard}
    <div class="nextcard">
      <span class="dim">Up next</span>
      <strong>{chapters[nextIdx]?.name ?? 'Next episode'}</strong>
      <div class="row">
        <button class="btn primary" onclick={() => go(-1)}>Play now <Icon name="forward" size={16} /></button>
        <button class="btn ghost" onclick={() => (nextDismissed = true)} aria-label="Dismiss">Not now</button>
      </div>
    </div>
  {/if}

  {#if upNext !== null}
    <div class="end up">
      <span>Up next in {upNext} s</span>
      <button class="btn" onclick={cancelUpNext}>Cancel</button>
      <button class="btn primary" onclick={() => { cancelUpNext(); go(-1) }}>Play now</button>
    </div>
  {/if}

  {#if startOverAt !== null && !error}
    <button class="startover" onclick={startOver}><Icon name="replay" size={16} /> Start over</button>
  {/if}

  {#if activeSkip && !error}
    <button class="skip" onclick={skip}><Icon name="skip" size={16} /> {skipLabel(activeSkip)} <kbd>{hint('p-skip-intro')}</kbd></button>
  {/if}

  <div class="top" class:hide={!chrome && playing}>
    <button class="ic" onclick={onclose} aria-label="Close player" title="Close (Esc)"><Icon name="back" size={20} /></button>
    <div class="titles selectable">
      <strong>{title}</strong>
      <span>{chapter?.name}{#if cur && cur.quality && cur.quality !== 'Downloaded'} · {cur.quality}{:else if cur?.quality === 'Downloaded'} · Downloaded{/if}{#if via} · via {via}{/if}</span>
    </div>
    {#if data.mpv && cur && !cur.local}
      <button class="ic" onclick={() => { playExternal({ ...ctx, index }, cur); onclose() }} aria-label="Open in mpv" title="Open in mpv"><Icon name="external" size={18} /></button>
    {/if}
    <button class="ic" onclick={() => (menu = menu === 'help' ? 'none' : 'help')} aria-label="Keyboard shortcuts" title="Shortcuts (?)"><Icon name="help" size={18} /></button>
  </div>

  <div class="bottom" class:hide={!chrome && playing} onmousedown={(e) => { if (!(e.target as HTMLElement).closest('input')) e.preventDefault() }}>
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="seek" bind:this={bar} onpointerdown={barDown} onpointermove={barMove} onpointerup={barUp} onpointerleave={barLeave} onpointercancel={barCancel} onlostpointercapture={barCancel}
      role="slider" tabindex="-1" aria-label="Seek" aria-valuemin="0" aria-valuemax={Math.round(duration)} aria-valuenow={Math.round(time)} aria-valuetext={clock(time)}>
      <div class="track">
        <div class="buf" style="width: {pct(bufferedTo)}"></div>
        {#each skips as s}<div class="seg" style="left: {pct(s.start)}; width: {pct(s.end - s.start)}" title={skipLabel(s)}></div>{/each}
        <div class="done" style="width: {pct(time)}"></div>
        <div class="knob" style="left: {pct(time)}"></div>
      </div>
      {#if hoverAt !== null}
        <div class="tip" style="left: {pct(hoverAt)}">{clock(hoverAt)}</div>
        {#if thumbOn}<canvas class="thumb" bind:this={thumbCv} style="left: clamp(80px, {pct(hoverAt)}, calc(100% - 80px))"></canvas>{/if}
      {/if}
    </div>
    <div class="row">
      <button class="ic" onclick={() => go(1)} disabled={!hasPrev} aria-label="Previous episode" title="Previous episode (P)"><Icon name="prev" size={20} /></button>
      <button class="ic big" onclick={toggle} aria-label={playing ? 'Pause' : 'Play'} title={playing ? 'Pause (K)' : 'Play (K)'}><Icon name={playing ? 'pause' : 'play'} size={24} /></button>
      <button class="ic" onclick={() => go(-1)} disabled={!hasNext} aria-label="Next episode" title="Next episode (N)"><Icon name="skip" size={20} /></button>
      <button class="ic" onclick={() => seekBy(-playerPrefs.skipSeconds)} aria-label="Back {playerPrefs.skipSeconds} seconds" title="Back {playerPrefs.skipSeconds} s (J)"><Icon name="back10" size={20} /></button>
      <button class="ic" onclick={() => seekBy(playerPrefs.skipSeconds)} aria-label="Forward {playerPrefs.skipSeconds} seconds" title="Forward {playerPrefs.skipSeconds} s (L)"><Icon name="fwd10" size={20} /></button>
      <button class="ic txt" onclick={() => seekBy(85)} aria-label="Skip 85 seconds" title="Skip 85 s: for openings no database knows">+85</button>
      <div class="vol">
        <button class="ic" onclick={toggleMute} aria-label={playerPrefs.muted ? 'Unmute' : 'Mute'} title="Mute (M)"><Icon name={playerPrefs.muted || playerPrefs.volume === 0 ? 'mute' : 'volume'} size={20} /></button>
        <input type="range" min="0" max="1" step="0.01" value={playerPrefs.muted ? 0 : playerPrefs.volume} aria-label="Volume"
          oninput={(e) => setVolume(Number(e.currentTarget.value))} />
      </div>
      <span class="clock">{#if playerPrefs.timeMode === 'remaining' && duration}−{clock(remaining)}{:else}{clock(time)}{/if}{#if playerPrefs.timeMode === 'both'} <i>/</i> {duration ? clock(duration) : '--:--'}{#if duration && speed === 1} <small>−{clock(remaining)}</small>{/if}{/if}{#if speed !== 1} <small>{speed}×</small>{/if}</span>
      <span class="grow"></span>
      <button class="ic" class:on={subId !== 'off'} onclick={() => (menu = menu === 'subs' ? 'none' : 'subs')} aria-label="Subtitles" title="Subtitles (C)"><Icon name="cc" size={20} /></button>
      <button class="ic" onclick={() => (menu = menu === 'episodes' ? 'none' : 'episodes')} aria-label="Episodes" title="Episodes (E)" disabled={!!player.local}><Icon name="list" size={20} /></button>
      <button class="ic" onclick={() => (menu = menu === 'settings' ? 'none' : 'settings')} aria-label="Playback settings" title="Settings"><Icon name="settings" size={20} /></button>
      <button class="ic" class:on={party.status !== 'off'} onclick={() => { menu = 'none'; partyOpen = !partyOpen }} aria-label="Watch together" title="Watch together"><Icon name="people" size={20} /></button>
      <button class="ic" onclick={openCast} aria-label="Play on another screen" title="Play on a TV or phone"><Icon name="cast" size={20} /></button>
      <button class="ic" onclick={pip} aria-label="Picture in picture" title="Picture in picture"><Icon name="pip" size={19} /></button>
      <button class="ic" onclick={shot} aria-label="Screenshot" title="Save a screenshot (Shift+S)"><Icon name="image" size={20} /></button>
      <button class="ic" onclick={toggleFullscreen} aria-label={fullscreen ? 'Exit full screen' : 'Full screen'} title="Full screen (F)"><Icon name={fullscreen ? 'unfullscreen' : 'fullscreen'} size={20} /></button>
    </div>
  </div>

  {#if partyOpen}
    <PartyPanel hello={() => beat('hello')} bind:offset={partyOffset} elsewhere={partyElsewhere} onclose={() => (partyOpen = false)} />
  {/if}

  {#if castOpen}
    <CastPanel source={castSource} duration={duration} onprogress={castProgress} onclose={closeCast} />
  {/if}

  {#if menu !== 'none'}
    <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
    <div class="menu panel" onclick={(e) => e.stopPropagation()} onmousedown={(e) => { if (!(e.target as HTMLElement).closest('input, select')) e.preventDefault() }}>
      {#if menu === 'settings'}
        <h4>Speed</h4>
        <div class="chips">
          {#each [0.5, 0.75, 1, 1.25, 1.5, 2] as s}<button class="chip" class:on={speed === s} onclick={() => setSpeed(s)}>{s}×</button>{/each}
        </div>
        {#if videos.length > 1}
          <h4>Source</h4>
          <ul>{#each videos as v, i}<li><button class:on={i === vIdx} onclick={() => switchSource(i)}>{v.quality || `Stream ${i + 1}`}</button></li>{/each}</ul>
        {/if}
        {#if levels.length > 1}
          <h4>Quality</h4>
          <ul>
            <li><button class:on={level === -1} onclick={() => setLevel(-1)}>Auto</button></li>
            {#each levels as l}<li><button class:on={level === l.id} onclick={() => setLevel(l.id)}>{l.label}</button></li>{/each}
          </ul>
        {/if}
        {#if audio.length > 1}
          <h4>Audio</h4>
          <ul>{#each audio as a}<li><button class:on={audioSel === a.id} onclick={() => setAudio(a.id)}>{a.label}</button></li>{/each}</ul>
        {/if}
        <h4>Loudness</h4>
        <div class="seg2">
          {#each [[1, '100%'], [1.5, '150%'], [2, '200%']] as [v, l]}
            <button class:on={playerPrefs.boost === v} onclick={() => { playerPrefs.boost = v as 1; savePlayerPrefs(); applyAudio() }}>{l}</button>
          {/each}
        </div>
        <h4>Dialogue</h4>
        <div class="seg2">
          <button class:on={!playerPrefs.night} onclick={() => setNight(false)}>Off</button>
          <button class:on={playerPrefs.night} onclick={() => setNight(true)}>Night mode</button>
        </div>
        <p class="note">Night mode evens out loud and quiet moments and lifts speech a little.</p>
        {#if ctx.malId}
          <h4>Episodes</h4>
          <label class="check"><input type="checkbox" bind:checked={playerPrefs.skipFiller} onchange={savePlayerPrefs} /> Skip filler episodes</label>
          <p class="note">Autoplay and Next pass over filler. AniList keeps one number, so watching the episode after a filler run counts the filler too.</p>
        {/if}
        <h4>Picture</h4>
        <div class="seg2">
          <button class:on={playerPrefs.fit === 'contain'} onclick={() => { playerPrefs.fit = 'contain'; savePlayerPrefs() }}>Fit</button>
          <button class:on={playerPrefs.fit === 'cover'} onclick={() => { playerPrefs.fit = 'cover'; savePlayerPrefs() }}>Fill</button>
        </div>
        <label class="slide">Brightness <input type="range" min="50" max="150" step="5" bind:value={playerPrefs.brightness} onchange={savePlayerPrefs} /><span>{playerPrefs.brightness}%</span></label>
        <label class="slide">Contrast <input type="range" min="50" max="150" step="5" bind:value={playerPrefs.contrast} onchange={savePlayerPrefs} /><span>{playerPrefs.contrast}%</span></label>
        <label class="slide">Colour <input type="range" min="0" max="200" step="10" bind:value={playerPrefs.saturation} onchange={savePlayerPrefs} /><span>{playerPrefs.saturation}%</span></label>
        <button class="btn" onclick={() => { playerPrefs.brightness = playerPrefs.contrast = playerPrefs.saturation = 100; savePlayerPrefs() }}>Reset picture</button>
        <h4>Sleep timer</h4>
        <div class="seg2">
          {#each [['off', 'Off'], [15, '15 m'], [30, '30 m'], [60, '1 h'], ['end', 'Episode']] as [v, l]}
            <button class:on={sleepMode === v} onclick={() => setSleep(v as 'off')}>{l}</button>
          {/each}
        </div>
      {:else if menu === 'subs'}
        <h4>Subtitles</h4>
        <ul>
          <li><button class:on={subId === 'off'} onclick={() => chooseSub('off')}>Off</button></li>
          {#each tracks as t}<li><button class:on={subId === t.id} onclick={() => chooseSub(t.id)}>{t.label}</button></li>{/each}
        </ul>
        <label class="file btn">Add a subtitle file…<input type="file" accept=".srt,.vtt,.ass,.ssa,text/*" onchange={addSubFile} hidden /></label>
        {#if tracks.length > 1}
          <h4>Second subtitle</h4>
          {#if subAss}
            <p class="note">Styled (ASS) subtitles stay single. Turn them off above to use two.</p>
          {:else}
            <ul>
              <li><button class:on={sub2Id === 'off'} onclick={() => chooseSub2('off')}>Off</button></li>
              {#each tracks.filter((t) => t.id !== subId) as t}<li><button class:on={sub2Id === t.id} onclick={() => chooseSub2(t.id)}>{t.label}</button></li>{/each}
            </ul>
            <p class="note">Shows at the top. Works with SRT, VTT and HLS text. Styled (ASS) tracks can only be the first one.</p>
          {/if}
        {/if}
        <h4>Timing</h4>
        <div class="row2">
          <button class="btn" onclick={() => nudgeDelay(-0.1)} title="Earlier (Z)">−0.1 s</button>
          <span class="dim">{subDelay >= 0 ? '+' : ''}{subDelay.toFixed(1)} s</span>
          <button class="btn" onclick={() => nudgeDelay(0.1)} title="Later (X)">+0.1 s</button>
        </div>
        <h4>Look</h4>
        <label class="slide">Size <input type="range" min="60" max="220" step="10" bind:value={playerPrefs.subSize} onchange={savePlayerPrefs} /><span>{playerPrefs.subSize}%</span></label>
        <label class="slide">Height <input type="range" min="0" max="35" step="1" bind:value={playerPrefs.subLift} onchange={savePlayerPrefs} /><span>{playerPrefs.subLift}%</span></label>
        <div class="seg2">
          {#each [['none', 'Plain'], ['shadow', 'Outline'], ['box', 'Box']] as [v, l]}
            <button class:on={playerPrefs.subBg === v} onclick={() => { playerPrefs.subBg = v as 'none'; savePlayerPrefs() }}>{l}</button>
          {/each}
        </div>
        <div class="seg2">
          {#each [['sans', 'Sans'], ['serif', 'Serif'], ['mono', 'Mono'], ['casual', 'Casual']] as [v, l]}
            <button class:on={playerPrefs.subFont === v} onclick={() => { playerPrefs.subFont = v as 'sans'; savePlayerPrefs() }}>{l}</button>
          {/each}
        </div>
        <div class="seg2">
          {#each ['#ffffff', '#ffe066', '#7ee8fa', '#9dff9d', '#ff9ec7'] as c}
            <button class:on={playerPrefs.subColor === c} style="color: {c}" aria-label="Colour {c}" onclick={() => { playerPrefs.subColor = c; savePlayerPrefs() }}>Aa</button>
          {/each}
        </div>
        <p class="note">Styled (ASS) subtitles keep the look their authors gave them. More in Settings → Player.</p>
      {:else if menu === 'episodes'}
        <h4>Episodes</h4>
        <ul class="eps">
          {#each chapters as c, i (c.url + i)}
            <li><button class:on={i === index} onclick={() => { index = i; menu = 'none' }}>{c.name}{#if chapterTags[i]}<span class="tag">{chapterTags[i]}</span>{/if}</button></li>
          {/each}
        </ul>
      {:else}
        <h4>Shortcuts</h4>
        <dl>
          {#each HELP as [id, text]}<dt>{keysOf(id).map(pretty).join(', ') || '—'}</dt><dd>{text}</dd>{/each}
          <dt>wheel, double click</dt><dd>Volume, full screen (see Player settings)</dd>
        </dl>
        <p class="note">Change any of these under Settings → Shortcuts.</p>
      {/if}
    </div>
  {/if}
</div>

<style>
  .player {
    position: fixed; inset: 40px 0 0 0; z-index: 60; background: #000; color: #fff; outline: none; overflow: hidden;
    --radius-p: var(--radius);
  }
  .player:fullscreen, .player.fs { inset: 0; }
  .player { animation: fade 0.25s var(--ease); }
  .player.idle { cursor: none; }
  .player.away { display: none; }
  video { position: absolute; inset: 0; width: 100%; height: 100%; object-fit: var(--fit, contain); background: #000; }
  .subs {
    position: absolute; left: 6%; right: 6%; bottom: var(--sub-lift, 6%); display: grid; justify-items: center; gap: 2px; pointer-events: none;
    transition: bottom 0.2s cubic-bezier(0.22, 1, 0.36, 1); z-index: 2;
  }
  .subs.lifted { bottom: calc(var(--sub-lift, 6%) + 76px); }
  .subs.top { top: 56px; bottom: auto; }
  .subs p {
    margin: 0; text-align: center; font-family: var(--sub-font, var(--font-ui)); color: var(--sub-color, #fff); font-weight: var(--sub-weight, 600); line-height: 1.3; white-space: pre-wrap;
    font-size: calc(clamp(1.1rem, 2.5vw, 2.1rem) * var(--sub-size, 1)); padding: 0.05em 0.4em; max-width: 100%;
  }
  .subs[data-bg='shadow'] p { text-shadow: 0 0 2px #000, 0 0 4px #000, 1px 1px 3px #000, -1px -1px 3px #000; }
  .subs[data-bg='box'] p { background: var(--sub-box, oklch(0 0 0 / 0.72)); border-radius: 4px; }
  .subs :global(i) { font-style: italic; }
  .swarm { position: absolute; left: 50%; top: calc(50% + 44px); transform: translateX(-50%); font-size: 0.85rem; color: var(--dim); }
  .osd {
    position: absolute; top: 72px; left: 50%; transform: translateX(-50%); z-index: 4; padding: var(--s2) var(--s4); border-radius: var(--radius);
    background: oklch(0 0 0 / 0.72); font-size: 0.95rem; pointer-events: none;
  }
  .spin { position: absolute; inset: 0; display: grid; place-items: center; pointer-events: none; z-index: 3; }
  .spin span { width: 46px; height: 46px; border-radius: 50%; border: 3px solid oklch(1 0 0 / 0.25); border-top-color: var(--accent); animation: spin 0.8s linear infinite; }
  @keyframes spin { to { transform: rotate(360deg); } }
  .fail, .end { animation: fade 0.35s var(--ease) both; position: absolute; z-index: 5; display: grid; justify-items: center; gap: var(--s3); }
  .fail { inset: 0; place-content: center; padding: var(--s6); text-align: center; background: oklch(0 0 0 / 0.7); }
  .fail p { max-width: 52ch; }
  .fail .row, .end { display: flex; gap: var(--s2); flex-wrap: wrap; justify-content: center; align-items: center; }
  .end { left: 50%; bottom: 120px; transform: translateX(-50%); padding: var(--s3) var(--s4); background: oklch(0 0 0 / 0.78); border-radius: calc(var(--radius) + 2px); }
  .nextcard { animation: slidein 0.4s var(--ease) both; position: absolute; z-index: 6; right: 24px; bottom: 150px; display: grid; gap: 6px; padding: var(--s3) var(--s4); max-width: 320px; background: oklch(0 0 0 / 0.82); border-radius: calc(var(--radius) + 2px); backdrop-filter: blur(8px); }
  .nextcard strong { font-size: 0.95rem; }
  .nextcard .row { display: flex; gap: var(--s2); margin-top: 4px; }
  .skip {
    animation: slidein 0.35s var(--ease) both;
    position: absolute; right: var(--s5); bottom: 110px; z-index: 5; display: flex; align-items: center; gap: var(--s2); height: 2.4rem; padding: 0 var(--s4);
    border-radius: var(--radius); border: 1px solid oklch(1 0 0 / 0.5); background: oklch(0 0 0 / 0.72); color: #fff; font-weight: 600; cursor: pointer; backdrop-filter: blur(6px);
  }
  .skip:hover { background: var(--accent); color: var(--on-accent); border-color: var(--accent); }
  .startover {
    animation: slidein 0.35s var(--ease) both;
    position: absolute; left: var(--s5); bottom: 110px; z-index: 5; display: flex; align-items: center; gap: var(--s2); height: 2.4rem; padding: 0 var(--s4);
    border-radius: var(--radius); border: 1px solid oklch(1 0 0 / 0.5); background: oklch(0 0 0 / 0.72); color: #fff; font-weight: 600; cursor: pointer; backdrop-filter: blur(6px);
  }
  .startover:hover { background: var(--accent); color: var(--on-accent); border-color: var(--accent); }
  kbd { font-family: var(--font-legend); font-size: 0.68rem; border: 1px solid oklch(1 0 0 / 0.4); border-radius: 4px; padding: 0 5px; opacity: 0.8; }
  .top, .bottom { position: absolute; left: 0; right: 0; z-index: 6; transition: opacity 0.2s, transform 0.2s; }
  .top { top: 0; display: flex; align-items: center; gap: var(--s3); padding: var(--s3) var(--s4) var(--s6); background: linear-gradient(oklch(0 0 0 / 0.78), oklch(0 0 0 / 0)); }
  .top.hide { opacity: 0; transform: translateY(-8px); pointer-events: none; }
  .titles { display: grid; margin-right: auto; min-width: 0; }
  .titles strong, .titles span { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .titles span { color: oklch(1 0 0 / 0.72); font-size: 0.88rem; }
  .bottom { bottom: 0; padding: var(--s6) var(--s4) var(--s3); background: linear-gradient(oklch(0 0 0 / 0), oklch(0 0 0 / 0.82)); }
  .bottom.hide { opacity: 0; transform: translateY(8px); pointer-events: none; }
  .ic {
    width: 2.3rem; height: 2.3rem; display: grid; place-items: center; border: 0; background: transparent; color: #fff; border-radius: var(--radius); cursor: pointer; flex: none;
  }
  .ic:hover:not(:disabled) { background: oklch(1 0 0 / 0.16); }
  .ic:disabled { opacity: 0.35; cursor: default; }
  .ic.on { color: var(--accent); }
  .ic.txt { width: auto; padding: 0 var(--s2); font-family: var(--font-legend); font-size: 0.78rem; letter-spacing: 0.04em; }
  .ic.big { width: 2.8rem; }
  .ic.big :global(svg), .ic :global(svg[data-fill]) { fill: currentColor; }
  .ic.big :global(svg) { fill: currentColor; }
  .row { display: flex; align-items: center; gap: var(--s1); }
  .grow { flex: 1; }
  .clock { font-size: 0.88rem; margin-left: var(--s2); white-space: nowrap; font-variant-numeric: tabular-nums; }
  .clock i { opacity: 0.5; font-style: normal; }
  .clock small { opacity: 0.6; margin-left: var(--s2); }
  .vol { display: flex; align-items: center; }
  .vol input { width: 0; opacity: 0; transition: width 0.18s, opacity 0.18s; accent-color: var(--accent); margin: 0; }
  .vol:hover input, .vol:focus-within input { width: 80px; opacity: 1; margin: 0 var(--s2) 0 0; }
  .seek { position: relative; height: 22px; display: grid; align-items: center; cursor: pointer; touch-action: none; }
  .track { position: relative; height: 4px; border-radius: 99px; background: oklch(1 0 0 / 0.28); transition: height 0.12s; }
  .seek:hover .track, .seek:active .track { height: 7px; }
  .track > div { position: absolute; top: 0; bottom: 0; border-radius: 99px; }
  .buf { left: 0; background: oklch(1 0 0 / 0.32); }
  .seg { background: color-mix(in oklch, var(--accent) 55%, transparent); border-radius: 0; }
  .done { left: 0; background: var(--accent); }
  .knob { top: 50% !important; bottom: auto !important; width: 13px; height: 13px; margin: -6.5px 0 0 -6.5px; background: #fff; border-radius: 50%; transform: scale(0); transition: transform 0.12s; }
  .seek:hover .knob, .seek:active .knob { transform: scale(1); }
  .tip { position: absolute; bottom: 26px; transform: translateX(-50%); padding: 2px 8px; border-radius: 6px; background: oklch(0 0 0 / 0.85); font-size: 0.8rem; pointer-events: none; }
  .thumb { position: absolute; bottom: 52px; transform: translateX(-50%); width: 160px; height: auto; border-radius: 6px; border: 2px solid oklch(1 0 0 / 0.6); background: #000; pointer-events: none; }
  .menu {
    animation: pop 0.22s var(--ease) both; transform-origin: bottom right;
    position: absolute; z-index: 8; right: var(--s4); bottom: 92px; width: min(300px, 90%); max-height: min(70%, 520px); overflow-y: auto; padding: var(--s3);
    background: color-mix(in oklch, var(--panel) 94%, #000); color: var(--text); box-shadow: var(--shadow);
  }
  .menu h4 { margin: var(--s3) 0 var(--s2); font-family: var(--font-legend); text-transform: uppercase; letter-spacing: 0.06em; font-size: 0.72rem; color: var(--faint); }
  .menu h4:first-child { margin-top: 0; }
  .menu ul { list-style: none; margin: 0; padding: 0; display: grid; gap: 1px; }
  .menu li button {
    width: 100%; text-align: left; border: 0; background: transparent; color: inherit; padding: 6px var(--s3); border-radius: calc(var(--radius) - 2px); cursor: pointer;
    white-space: nowrap; overflow: hidden; text-overflow: ellipsis;
  }
  .menu li button:hover { background: var(--panel-2); }
  .menu li button.on { background: var(--accent-soft); color: var(--text); font-weight: 600; }
  .menu li button.on::before { content: '• '; color: var(--accent); }
  .chips { display: flex; flex-wrap: wrap; gap: var(--s1); }
  .seg2 { display: inline-flex; border: 1px solid var(--line); border-radius: var(--radius); padding: 2px; gap: 2px; margin-top: var(--s2); }
  .seg2 button { border: 0; background: transparent; color: var(--dim); padding: 4px var(--s3); border-radius: calc(var(--radius) - 3px); cursor: pointer; }
  .seg2 button.on { background: var(--panel-2); color: var(--text); }
  .row2 { display: flex; align-items: center; justify-content: space-between; gap: var(--s2); }
  .slide { display: grid; grid-template-columns: 4.2rem 1fr 3rem; align-items: center; gap: var(--s2); font-size: 0.9rem; }
  .slide input { accent-color: var(--accent); }
  .slide span { text-align: right; color: var(--dim); }
  .file { display: inline-flex; margin-top: var(--s2); cursor: pointer; }
  .note { color: var(--faint); font-size: 0.8rem; margin-top: var(--s2); }
  .eps { max-height: 360px; overflow-y: auto; }
  .menu .tag { margin-left: var(--s2); font-size: 0.7rem; color: var(--dim); border: 1px solid var(--line); border-radius: 99px; padding: 0 6px; }
  .check { display: flex; align-items: center; gap: var(--s2); font-size: 0.9rem; margin-top: var(--s2); }
  .check input { accent-color: var(--accent); }
  dl { display: grid; grid-template-columns: auto 1fr; gap: 4px var(--s4); margin: 0; font-size: 0.88rem; }
  dt { font-family: var(--font-legend); color: var(--accent); white-space: nowrap; }
  dd { margin: 0; color: var(--dim); }
</style>
