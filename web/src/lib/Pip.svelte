<script lang="ts">
  import { onMount } from 'svelte'
  import { emit, listen } from '@tauri-apps/api/event'
  import { invoke } from '@tauri-apps/api/core'
  import { getCurrentWindow } from '@tauri-apps/api/window'
  import { stream, absolutize } from './stream'
  import { isMedia } from './media'
  import Icon from './Icon.svelte'
  import { activeAt, cleanCueText, parseCues, sniffFormat, type Cue } from './subs'

  interface PTrack { id: string; label: string; kind: 'ext' | 'hls' | 'file'; url?: string; idx?: number; text?: string; local?: boolean }
  interface Init { tracks: PTrack[]; subId: string; subDelay: number; subStyle: string; subBg: string; subLocal: boolean; url: string; kind: 'hls' | 'dash' | 'file'; headers: [string, string][]; converted: boolean; time: number; paused: boolean; title: string; rate: number; volume: number; arrow: number; skip: number }

  let el: HTMLVideoElement | undefined = $state()
  let title = $state('')
  let playing = $state(false)
  let time = $state(0)
  let duration = $state(0)
  let buffering = $state(true)
  let bar = $state(true)
  let hide: number | undefined
  let hls: any = null
  let dash: any = null
  let blobUrl = ''
  let headers: [string, string][] = []
  let local = false
  let tracks = $state<PTrack[]>([])
  let subId = $state('off')
  let subHtml = $state<string[]>([])
  let subStyle = $state('')
  let subBg = $state('shadow')
  let menu = $state(false)
  let subDelay = 0
  let cues: Cue[] = []
  let subRaf: number | undefined
  let subToken = 0
  let jassub: any = null
  let arrow = 5 // seconds for the arrow keys, from the player's settings
  let vol = $state(1)
  const win = getCurrentWindow()

  function wake() { bar = true; clearTimeout(hide); hide = window.setTimeout(() => { if (playing) bar = false }, 2500) }

  function proxiedLoader(Hls: any, headers: [string, string][]) {
    const Base = Hls.DefaultConfig.loader
    return class extends Base {
      load(context: any, config: any, callbacks: any) {
        const original = context.url
        const wrapped = {
          ...callbacks,
          onSuccess: (response: any, stats: any, ctx2: any, net: any) => {
            const fin = net?.getResponseHeader?.('x-final-url') || original
            response.url = fin; ctx2.url = fin
            callbacks.onSuccess(response, stats, ctx2, net)
          },
        }
        context.url = stream(original, headers)
        super.load(context, config, wrapped)
      }
    }
  }

  async function selectSub(id: string) {
    const my = ++subToken
    subId = id
    subHtml = []
    cues = []
    clearTimeout(subRaf)
    try { await jassub?.destroy?.() } catch { /* gone */ }
    jassub = null
    if (el) for (const t of Array.from(el.textTracks)) if (t.mode === 'showing') t.mode = 'hidden'
    if (id === 'off') { if (hls) hls.subtitleTrack = -1; return }
    const t = tracks.find((x) => x.id === id)
    if (!t || !el) return
    try {
      if (t.kind === 'hls') {
        if (!hls) return
        hls.subtitleTrack = t.idx
        hls.subtitleDisplay = true
        await new Promise((r) => setTimeout(r, 300))
        const tt = Array.from(el.textTracks).find((x) => x.kind === 'subtitles' || x.kind === 'captions')
        if (!tt) return
        tt.mode = 'hidden'
        // read the cues here so the subtitle delay applies to them too
        const tick = () => {
          const at = (el?.currentTime ?? 0) - subDelay
          const a = Array.from(tt.cues ?? []).filter((c: any) => c.startTime <= at && c.endTime > at).map((c: any) => cleanCueText(c.text))
          if (a.join('|') !== subHtml.join('|')) subHtml = a
          subRaf = window.setTimeout(tick, 100)
        }
        tick()
        return
      }
      const text = t.text ?? (await (await fetch(local || t.local ? t.url! : stream(t.url!, headers))).text())
      if (my !== subToken) return
      if (sniffFormat(text, t.url ?? '') === 'ass') {
        const { default: JASSUB } = await import('jassub')
        if (my !== subToken || !el) return
        jassub = new JASSUB({ video: el, subContent: text, timeOffset: -subDelay, queryFonts: false } as any)
        await jassub.ready
      } else {
        cues = parseCues(text)
        if (!cues.length) throw new Error('no cues')
        const tick = () => {
          if (el && cues.length) {
            const a = activeAt(cues, el.currentTime - subDelay).map((c) => c.html)
            if (a.join('|') !== subHtml.join('|')) subHtml = a
          }
          subRaf = window.setTimeout(tick, 100)
        }
        tick()
      }
    } catch { if (my === subToken) subId = 'off' }
  }

  async function start(i: Init) {
    title = i.title
    headers = i.headers
    local = i.subLocal
    tracks = i.tracks
    subStyle = i.subStyle
    subBg = i.subBg
    subDelay = i.subDelay
    arrow = i.arrow || 5
    vol = i.volume
    if (!el) return
    // subtitles start once the stream is attached, on the same track as the main player
    queueMicrotask(() => setTimeout(() => { if (i.subId !== 'off') selectSub(i.subId) }, i.kind === 'hls' ? 1200 : 0))
    el.volume = i.volume
    el.playbackRate = i.rate
    const begin = () => { if (!el) return; if (i.time > 1) el.currentTime = i.time; if (!i.paused) el.play().catch(() => {}) }
    if (i.kind === 'hls') {
      const { default: Hls } = await import('hls.js')
      if (Hls.isSupported()) {
        hls = new Hls({ startPosition: i.time > 1 ? i.time : -1, maxBufferLength: 90, loader: (i.converted ? Hls.DefaultConfig.loader : proxiedLoader(Hls, i.headers)) as any })
        hls.on(Hls.Events.MANIFEST_PARSED, () => { if (!i.paused) el?.play().catch(() => {}) })
        hls.loadSource(i.url)
        hls.attachMedia(el)
        return
      }
    }
    if (i.kind === 'dash') {
      const dashjs = await import('dashjs')
      const text = absolutize(await (await fetch(stream(i.url, i.headers))).text(), i.url)
      blobUrl = URL.createObjectURL(new Blob([text], { type: 'application/dash+xml' }))
      dash = dashjs.MediaPlayer().create()
      dash.updateSettings({ streaming: { text: { defaultEnabled: false } } })
      dash.addRequestInterceptor((req: any) => {
        if (!req.url.startsWith('blob:') && !isMedia(req.url, 'kstream')) req.url = stream(req.url, i.headers)
        return Promise.resolve(req)
      })
      dash.initialize(el, blobUrl, !i.paused, i.time > 1 ? i.time : undefined)
      return
    }
    el.src = i.url
    el.addEventListener('loadedmetadata', begin, { once: true })
    el.load()
  }

  let done = false
  async function finish(back: boolean) {
    if (done) return
    done = true
    clearTimeout(subRaf)
    try { jassub?.destroy?.() } catch { /* gone */ }
    await emit('pip-closed', { time: el?.currentTime ?? 0, ended: !!el?.ended, back, sub: subId, volume: el?.volume ?? vol })
    try { hls?.destroy() } catch { /* gone */ }
    try { dash?.destroy() } catch { /* gone */ }
    if (blobUrl) URL.revokeObjectURL(blobUrl)
    try { await invoke('pip_close') } catch { win.close().catch(() => {}) }
  }

  onMount(() => {
    const offs = [
      listen<Init>('pip-init', (e) => start(e.payload)),
      listen('pip-close', () => finish(true)),
      win.onCloseRequested((e) => { if (!done) { e.preventDefault(); finish(true) } }),
    ]
    emit('pip-ready', {})
    wake()
    return () => offs.forEach((p) => p.then((f) => f()))
  })

  const toggle = () => (el?.paused ? el.play() : el?.pause())
  const clock = (s: number) => { s = Math.max(0, Math.floor(s)); const m = Math.floor(s / 60); return `${m}:${String(s % 60).padStart(2, '0')}` }
  function seek(e: Event) { if (el) el.currentTime = Number((e.target as HTMLInputElement).value) }
  // the main window's volume is the one that counts: this only changes the mini window and is handed back on close
  function setVol(v: number) { vol = Math.min(1, Math.max(0, Math.round(v * 100) / 100)); if (el) el.volume = vol }
  function onKey(e: KeyboardEvent) {
    if (e.key === ' ') { e.preventDefault(); toggle() }
    else if (e.key === 'Escape') { if (menu) menu = false; else finish(false) }
    else if (e.key.toLowerCase() === 'c' && tracks.length) selectSub(subId === 'off' ? tracks[0].id : 'off')
    else if (e.key === 'ArrowRight' && el) el.currentTime += arrow
    else if (e.key === 'ArrowLeft' && el) el.currentTime -= arrow
    else if (e.key === 'ArrowUp') setVol(vol + 0.05)
    else if (e.key === 'ArrowDown') setVol(vol - 0.05)
    wake()
  }
</script>

<svelte:window onkeydown={onKey} />

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="pip" onmousemove={wake} onmouseleave={() => playing && (bar = false)}>
  <video bind:this={el} ontimeupdate={() => (time = el?.currentTime ?? 0)} ondurationchange={() => (duration = el?.duration || 0)}
    onplaying={() => { playing = true; buffering = false; wake() }} onpause={() => { playing = false; bar = true }}
    onwaiting={() => (buffering = true)} oncanplay={() => (buffering = false)} onended={() => finish(false)}
    onclick={toggle} ondblclick={() => finish(true)} playsinline></video>
  <div class="subs" class:lifted={bar} data-bg={subBg} style={subStyle} aria-live="off">
    {#each subHtml as h}<p>{@html h}</p>{/each}
  </div>
  {#if buffering}<div class="spin"></div>{/if}
  {#if menu}
    <ul class="menu" role="menu">
      <li><button class:on={subId === 'off'} onclick={() => { selectSub('off'); menu = false }}>Subtitles off</button></li>
      {#each tracks as t}<li><button class:on={subId === t.id} onclick={() => { selectSub(t.id); menu = false }}>{t.label}</button></li>{/each}
    </ul>
  {/if}
  <div class="top" class:show={bar} data-tauri-drag-region>
    <span class="t" data-tauri-drag-region>{title}</span>
    <button onclick={() => finish(true)} title="Back to Koma" aria-label="Back to Koma"><Icon name="external" size={15} /></button>
    <button onclick={() => finish(false)} title="Close" aria-label="Close"><Icon name="close" size={15} /></button>
  </div>
  <div class="bot" class:show={bar}>
    <button onclick={toggle} aria-label={playing ? 'Pause' : 'Play'}><Icon name={playing ? 'pause' : 'play'} size={16} /></button>
    <span class="c">{clock(time)}</span>
    <input type="range" min="0" max={duration || 0} step="0.5" value={time} oninput={seek} aria-label="Seek" />
    <span class="c">{clock(duration)}</span>
    <input class="vol" type="range" min="0" max="1" step="0.05" value={vol} oninput={(e) => setVol(Number(e.currentTarget.value))} aria-label="Volume" />
    {#if tracks.length}<button class:on={subId !== 'off'} onclick={() => (menu = !menu)} aria-label="Subtitles" title="Subtitles (C)"><Icon name="cc" size={17} /></button>{/if}
  </div>
</div>

<style>
  :global(html, body) { margin: 0; background: #000; overflow: hidden; }
  .pip { position: fixed; inset: 0; background: #000; color: #fff; font-family: var(--font-ui, system-ui); user-select: none; }
  video { width: 100%; height: 100%; object-fit: contain; display: block; }
  .top, .bot { position: absolute; left: 0; right: 0; display: flex; align-items: center; gap: 6px; padding: 6px 8px; opacity: 0; transition: opacity 0.18s; pointer-events: none; }
  .top.show, .bot.show { opacity: 1; pointer-events: auto; }
  .top { top: 0; background: linear-gradient(#000c, transparent); }
  .bot { bottom: 0; background: linear-gradient(transparent, #000d); }
  .t { flex: 1; font-size: 0.78rem; font-weight: 600; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  button { all: unset; cursor: pointer; width: 26px; height: 26px; display: grid; place-items: center; border-radius: 6px; }
  button:hover { background: #fff3; }
  .c { font-size: 0.7rem; opacity: 0.85; min-width: 2.4em; text-align: center; }
  input[type='range'] { flex: 1; accent-color: var(--accent, #19c8ff); height: 4px; }
  input.vol { flex: 0 0 64px; }
  button.on { color: var(--accent, #19c8ff); }
  .subs { position: absolute; left: 4%; right: 4%; bottom: 6%; display: grid; justify-items: center; gap: 2px; pointer-events: none; transition: bottom 0.18s; }
  .subs.lifted { bottom: 44px; }
  .subs p {
    margin: 0; text-align: center; font-family: var(--sub-font, system-ui); color: var(--sub-color, #fff); font-weight: var(--sub-weight, 600); line-height: 1.25; white-space: pre-wrap;
    font-size: calc(clamp(0.8rem, 4.4vw, 1.5rem) * var(--sub-size, 1)); padding: 0.05em 0.4em; max-width: 100%;
  }
  .subs[data-bg='shadow'] p { text-shadow: 0 0 2px #000, 0 0 4px #000, 1px 1px 3px #000, -1px -1px 3px #000; }
  .subs[data-bg='box'] p { background: var(--sub-box, oklch(0 0 0 / 0.72)); border-radius: 4px; }
  .subs :global(i) { font-style: italic; }
  .menu { position: absolute; right: 8px; bottom: 40px; z-index: 3; margin: 0; padding: 4px; list-style: none; max-width: 80%; max-height: 60%; overflow-y: auto; border-radius: 8px; background: #111e; box-shadow: 0 10px 30px #000a; }
  .menu button { all: unset; cursor: pointer; display: block; width: auto; height: auto; padding: 5px 10px; border-radius: 6px; font-size: 0.78rem; white-space: nowrap; }
  .menu button:hover { background: #fff2; }
  .menu button.on { color: var(--accent, #19c8ff); font-weight: 700; }
  .spin { position: absolute; left: 50%; top: 50%; width: 30px; height: 30px; margin: -15px; border-radius: 50%; border: 3px solid #fff3; border-top-color: #fff; animation: r 0.8s linear infinite; pointer-events: none; }
  @keyframes r { to { transform: rotate(360deg); } }
</style>
