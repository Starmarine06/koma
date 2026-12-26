<script lang="ts">
  import { onMount, untrack } from 'svelte'
  import * as api from './api'
  import Icon from './Icon.svelte'
  import { reader, readerPrefs, saveReaderPrefs } from './readerstate.svelte'
  import { chapterNumber, errText } from './util'
  import { session, setProgress, entryFor } from './session.svelte'
  import { logPlayed } from './activity.svelte'
  import { toast } from './toast.svelte'
  import { touch } from './recent.svelte'
  import { record } from './history.svelte'
  import { actionFor } from './keys.svelte'
  import { downloadFor } from './data.svelte'
  import {
    resumeKey, startPage, spreadGroups, spreadStartOf, nextSpreadStart, displayOrder,
    clampZoom, zoomBy, clampPan, ZOOM_MAX,
  } from './readerlogic'

  let { onclose }: { onclose: () => void } = $props()

  type Pg = { src: string; headers?: [string, string][] }
  let index = $state(reader.ctx?.index ?? 0)
  let pages = $state<Pg[]>([])
  let page = $state(0)
  let loading = $state(true)
  let error = $state('')
  let bar = $state(true)
  let barTimer: number | undefined
  let scroller: HTMLDivElement | undefined = $state()
  let pagedEl: HTMLDivElement | undefined = $state()
  let zoomEl: HTMLDivElement | undefined = $state()
  let zoom = $state(1)
  let panX = $state(0)
  let panY = $state(0)
  let dragFrom: { x: number; y: number; px: number; py: number } | null = null
  // The key of the chapter whose saved position is settled. Empty while a position is being restored,
  // so neither the scroll handler nor the saver can overwrite the page we are about to open on.
  let settledKey = $state('')
  // Webtoon only: the page to scroll back to once it and the pages above it have loaded.
  let restoreTo = $state(0)
  let marked = new Set<number>()

  const ctx = $derived(reader.ctx!)
  const chapter = $derived(ctx.chapters[index])
  const number = $derived(chapterNumber(chapter, index, ctx.chapters.length))
  // a chapter opened from Downloads has no source address, so it is keyed by its title and chapter name
  const keyFor = (ch: { url: string; name: string }) =>
    ch.url ? resumeKey(ctx.sourceId, ch.url) : resumeKey(`dl${ctx.media?.id ?? reader.local?.id ?? ''}`, ch.name)
  const rkey = $derived(chapter ? keyFor(chapter) : '')
  let loadToken = 0
  const spreadOn = $derived(readerPrefs.mode === 'paged' && readerPrefs.spread)
  const groups = $derived(spreadGroups(pages.length, spreadOn, readerPrefs.coverAlone))
  const cur = $derived(groups.find((g) => g.includes(page)) ?? groups[0] ?? [])
  const counter = $derived(
    pages.length ? `${readerPrefs.mode === 'paged' ? cur.map((i) => i + 1).join('-') : page + 1} / ${pages.length}` : '',
  )

  async function load(i: number) {
    const my = ++loadToken
    loading = true
    error = ''
    pages = []
    page = 0
    settledKey = ''
    restoreTo = 0
    resetPan()
    zoom = 1
    const ch = ctx.chapters[i]
    const key = keyFor(ch)
    try {
      const dl = ctx.media ? downloadFor(ctx.media.id, 'manga', ch.name) : undefined
      let got: Pg[]
      if (reader.local) {
        got = (await api.downloadFiles(reader.local.id)).map((f) => ({ src: api.local(f) }))
      } else if (dl && dl.state === 'done') {
        got = (await api.downloadFiles(dl.id)).map((f) => ({ src: api.local(f) }))
      } else {
        const list = await api.srcPages(ctx.sourceId, ch.url)
        got = list.map((p) => ({ src: api.img(p.url, p.headers), headers: p.headers }))
      }
      if (my !== loadToken) return // another chapter was asked for meanwhile
      pages = got
      if (pages.length === 0) {
        error = 'This chapter has no pages.'
      } else {
        const saved = await api.resumeGet(key).catch(() => 0)
        if (my !== loadToken) return
        const target = startPage(saved, pages.length)
        restoreTo = target
        page = spreadStartOf(spreadGroups(pages.length, spreadOn, readerPrefs.coverAlone), target)
        // paged mode can show the page right away; webtoon waits for its images to lay out (see settle)
        if (readerPrefs.mode === 'paged' || target === 0) settledKey = key
      }
    } catch (e) {
      if (my === loadToken) error = errText(e)
    } finally {
      if (my === loadToken) {
        loading = false
        scroller?.scrollTo({ top: 0 })
      }
    }
  }

  $effect(() => {
    const i = index
    // only a chapter change reloads: the download list and history read in here must not
    untrack(() => {
      touch('manga', ctx?.media?.id)
      record(ctx?.media, ctx?.chapters?.[i]?.name ?? 'Chapter', 0)
      load(i)
    })
  })

  // warm the next few images so turning a page is instant
  $effect(() => {
    for (let k = 1; k <= 3; k++) {
      const p = pages[page + k]
      if (p) new Image().src = p.src
    }
  })

  // remember where the reader is; reaching the last page counts as finished, so the next open starts over
  $effect(() => {
    const p = page
    const n = pages.length
    const k = rkey
    if (!k || settledKey !== k || n === 0) return
    if (p <= 0 || p >= n - 1 || (readerPrefs.mode === 'paged' && cur.includes(n - 1))) api.resumeClear(k).catch(() => {})
    else api.resumeSet(k, p).catch(() => {})
  })

  async function finishChapter() {
    if (ctx.media && !marked.has(index)) logPlayed(ctx.media, number, 0)
    if (!ctx.media || marked.has(index) || !session.user) return
    marked.add(index)
    const have = entryFor(ctx.media.id, ctx.media.kind)?.progress ?? 0
    if (number > have) {
      try {
        if (await setProgress(ctx.media, number, ctx.total)) toast(`Chapter ${number} marked read on AniList`, 'ok')
      } catch (e) { toast('Couldn’t sync progress: ' + errText(e), 'error') }
    }
  }

  function goTo(p: number) {
    if (loading || !pages.length) return
    if (readerPrefs.mode === 'webtoon') {
      // scrolling there lets onScroll keep the page and the finished mark honest
      const img = scroller?.querySelectorAll<HTMLImageElement>('img.pg')[p]
      if (img && scroller) scroller.scrollTop = contentTop(img)
      return
    }
    page = p
    resetPan()
    if (groups.length && groups[groups.length - 1].includes(p)) finishChapter()
  }

  function step(d: number) {
    if (loading || !pages.length) return // nothing on screen yet, so nothing has been read
    if (readerPrefs.mode === 'webtoon') { scroller?.scrollBy({ top: d * (scroller.clientHeight * 0.85), behavior: 'smooth' }); return }
    const next = nextSpreadStart(groups, page, d)
    if (next === null) {
      if (d > 0) { finishChapter(); nextChapter() } else prevChapter()
      return
    }
    goTo(next)
  }
  // chapters are listed newest first
  const nextChapter = () => { if (index > 0) index -= 1; else toast('That was the last chapter.', 'info') }
  const prevChapter = () => { if (index < ctx.chapters.length - 1) index += 1 }

  function setMode(m: 'paged' | 'webtoon') {
    if (readerPrefs.mode === m) return
    if (m === 'webtoon') {
      // carry the current page over: scroll back to it once its images have laid out
      restoreTo = page
      settledKey = ''
    } else {
      page = spreadStartOf(spreadGroups(pages.length, readerPrefs.spread, readerPrefs.coverAlone), page)
      settledKey = rkey
      resetPan()
      zoom = 1
    }
    readerPrefs.mode = m
    saveReaderPrefs()
  }

  function onKey(e: KeyboardEvent) {
    // a focused slider keeps its arrow keys; Escape still closes
    if ((e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement) && e.key !== 'Escape') return
    wake() // keyboard use brings the top bar back, so its buttons are never invisible while focused
    if (readerPrefs.mode === 'paged' && (e.key === '+' || e.key === '=' || e.key === '-' || e.key === '0')) {
      e.preventDefault()
      if (e.key === '0') resetZoom()
      else zoomStep(e.key === '-' ? -1 : 1)
      return
    }
    const id = actionFor('reader', e)
    if (!id) return
    const strip = readerPrefs.mode === 'webtoon'
    if ((id === 'r-scroll-down' || id === 'r-scroll-up') && !strip) return
    e.preventDefault()
    switch (id) {
      case 'r-close': onclose(); break
      case 'r-right': step(readerPrefs.rtl ? -1 : 1); break
      case 'r-left': step(readerPrefs.rtl ? 1 : -1); break
      case 'r-next-page': step(1); break
      case 'r-prev-page': step(-1); break
      case 'r-scroll-down': scroller?.scrollBy({ top: 120 }); break
      case 'r-scroll-up': scroller?.scrollBy({ top: -120 }); break
      case 'r-next-chapter': nextChapter(); break
      case 'r-prev-chapter': prevChapter(); break
      case 'r-mode': setMode(readerPrefs.mode === 'paged' ? 'webtoon' : 'paged'); break
      case 'r-first': goTo(groups.length ? groups[0][0] : 0); break
      case 'r-last': goTo(groups.length ? groups[groups.length - 1][0] : 0); break
    }
  }

  function wake() {
    bar = true
    clearTimeout(barTimer)
    barTimer = window.setTimeout(() => (bar = false), 2600)
  }

  // top of a webtoon image in scroller content coordinates
  function contentTop(el: HTMLElement): number {
    if (!scroller) return 0
    return el.getBoundingClientRect().top - scroller.getBoundingClientRect().top + scroller.scrollTop
  }

  // runs as each webtoon image loads; once the target page and every page above it are in, scroll to it
  function settle() {
    if (settledKey || readerPrefs.mode !== 'webtoon' || !scroller) return
    const imgs = [...scroller.querySelectorAll<HTMLImageElement>('img.pg')]
    if (!imgs.slice(0, restoreTo + 1).every((im) => im.complete)) return
    const target = imgs[restoreTo]
    if (target && restoreTo > 0) scroller.scrollTop = contentTop(target)
    settledKey = rkey
  }

  function onScroll() {
    if (!scroller || !settledKey) return
    const imgs = scroller.querySelectorAll<HTMLImageElement>('img.pg')
    const mid = scroller.scrollTop + scroller.clientHeight / 2
    let at = 0
    imgs.forEach((im, i) => { if (contentTop(im) <= mid) at = i })
    // unloaded pages have no height, so the bottom only counts once every page is really there
    const bottom = scroller.scrollTop + scroller.clientHeight >= scroller.scrollHeight - 80 && [...imgs].every((im) => im.complete)
    page = bottom ? imgs.length - 1 : at
    if (bottom) finishChapter()
  }

  // paged clicks turn pages, except while zoomed (that drag is for panning) and on the second click of a double click
  function clickZone(e: MouseEvent) {
    if (readerPrefs.mode === 'webtoon' || zoom > 1 || e.detail > 1) return
    const x = e.clientX / window.innerWidth
    if (x < 0.33) step(readerPrefs.rtl ? 1 : -1)
    else if (x > 0.67) step(readerPrefs.rtl ? -1 : 1)
  }

  function resetPan() { panX = 0; panY = 0 }
  function resetZoom() { zoom = 1; resetPan() }

  // sets the zoom and keeps the pan inside the image's overflow
  function setZoom(z: number) {
    zoom = clampZoom(z)
    if (zoom === 1 || !zoomEl || !pagedEl) { resetPan(); return }
    panX = clampPan(panX, zoomEl.offsetWidth, pagedEl.clientWidth, zoom)
    panY = clampPan(panY, zoomEl.offsetHeight, pagedEl.clientHeight, zoom)
  }
  function zoomStep(dir: 1 | -1) { setZoom(zoomBy(zoom, dir > 0 ? 1.25 : 0.8)) }

  function onPanStart(e: PointerEvent) {
    if (zoom <= 1 || e.button !== 0 || !pagedEl) return
    dragFrom = { x: e.clientX, y: e.clientY, px: panX, py: panY }
    pagedEl.setPointerCapture(e.pointerId)
  }
  function onPanMove(e: PointerEvent) {
    if (!dragFrom || !zoomEl || !pagedEl) return
    panX = clampPan(dragFrom.px + e.clientX - dragFrom.x, zoomEl.offsetWidth, pagedEl.clientWidth, zoom)
    panY = clampPan(dragFrom.py + e.clientY - dragFrom.y, zoomEl.offsetHeight, pagedEl.clientHeight, zoom)
  }
  function onPanEnd() { dragFrom = null }

  $effect(() => { wake(); return () => clearTimeout(barTimer) })

  // focus moves into the reader and goes back to whatever opened it; Tab stays inside while it is open
  let dialog: HTMLDivElement | undefined = $state()

  // ctrl + wheel zooms paged mode and always stops the webview from zooming instead
  $effect(() => {
    const el = dialog
    if (!el) return
    const onWheel = (e: WheelEvent) => {
      if (!e.ctrlKey) return
      e.preventDefault()
      if (readerPrefs.mode === 'paged') setZoom(zoom * Math.exp(-e.deltaY * 0.0015))
    }
    el.addEventListener('wheel', onWheel, { passive: false })
    return () => el.removeEventListener('wheel', onWheel)
  })

  onMount(() => {
    const opener = document.activeElement as HTMLElement | null
    dialog?.focus()
    return () => opener?.focus?.()
  })
  function trapTab(e: KeyboardEvent) {
    if (e.key !== 'Tab' || !dialog) return
    const f = [...dialog.querySelectorAll<HTMLElement>('button:not(:disabled)')]
    if (!f.length) return
    const first = f[0], last = f[f.length - 1]
    const at = document.activeElement
    if (e.shiftKey && (at === first || at === dialog)) { e.preventDefault(); last.focus() }
    else if (!e.shiftKey && at === last) { e.preventDefault(); first.focus() }
  }
</script>

<svelte:window onkeydown={onKey} />

<div class="reader" bind:this={dialog} onmousemove={wake} onfocusin={wake} onkeydown={trapTab} role="dialog" aria-label="Reader" aria-modal="true" tabindex="-1">
  <div class="top" class:hide={!bar}>
    <button class="btn ghost icon" onclick={onclose} aria-label="Close reader" title="Close (Esc)"><Icon name="close" /></button>
    <div class="titles selectable">
      <strong>{ctx.title}</strong>
      <span class="dim">{chapter.name}</span>
    </div>
    <span class="legend count">{counter}</span>
    {#if readerPrefs.mode === 'paged'}
      <div class="zoom" role="group" aria-label="Zoom">
        <button class="btn icon" onclick={() => zoomStep(-1)} disabled={zoom <= 1} aria-label="Zoom out" title="Zoom out (-)">-</button>
        <button class="btn" onclick={resetZoom} aria-label="Reset zoom, now {Math.round(zoom * 100)} percent" title="Reset zoom (0)">{Math.round(zoom * 100)}%</button>
        <button class="btn icon" onclick={() => zoomStep(1)} disabled={zoom >= ZOOM_MAX} aria-label="Zoom in" title="Zoom in (+)">+</button>
      </div>
    {/if}
    <div class="seg">
      <button class:on={readerPrefs.mode === 'paged'} aria-pressed={readerPrefs.mode === 'paged'} onclick={() => setMode('paged')}>Paged</button>
      <button class:on={readerPrefs.mode === 'webtoon'} aria-pressed={readerPrefs.mode === 'webtoon'} onclick={() => setMode('webtoon')}>Webtoon</button>
    </div>
    {#if readerPrefs.mode === 'paged'}
      <button class="btn" onclick={() => { readerPrefs.fit = readerPrefs.fit === 'height' ? 'width' : 'height'; saveReaderPrefs() }} title="Fit">
        Fit {readerPrefs.fit}
      </button>
      <button class="btn" class:primary={readerPrefs.rtl} aria-pressed={readerPrefs.rtl} onclick={() => { readerPrefs.rtl = !readerPrefs.rtl; saveReaderPrefs() }} title="Right to left">RTL</button>
      <button class="btn" class:primary={readerPrefs.spread} aria-pressed={readerPrefs.spread} onclick={() => { readerPrefs.spread = !readerPrefs.spread; saveReaderPrefs() }} title="Show two pages side by side">Double page</button>
      {#if readerPrefs.spread}
        <button class="btn" class:primary={readerPrefs.coverAlone} aria-pressed={readerPrefs.coverAlone} onclick={() => { readerPrefs.coverAlone = !readerPrefs.coverAlone; saveReaderPrefs() }} title="Keep the cover on its own">Cover alone</button>
      {/if}
    {:else}
      <label class="gap">
        <span>Gap</span>
        <input type="range" min="0" max="40" step="2" bind:value={readerPrefs.gap} onchange={() => saveReaderPrefs()} aria-label="Gap between pages" />
        <span class="legend">{readerPrefs.gap}px</span>
      </label>
    {/if}
    <button class="btn icon" onclick={prevChapter} disabled={index >= ctx.chapters.length - 1} aria-label="Previous chapter" title="Previous chapter ["><Icon name="back" /></button>
    <button class="btn icon" onclick={nextChapter} disabled={index === 0} aria-label="Next chapter" title="Next chapter ]"><Icon name="forward" /></button>
  </div>

  {#if loading}
    <div class="state"><div class="skeleton box"></div><span class="dim">Loading pages…</span></div>
  {:else if error}
    <div class="state">
      <Icon name="alert" size={28} />
      <p class="err selectable">{error}</p>
      <button class="btn" onclick={() => load(index)}><Icon name="refresh" size={16} /> Try again</button>
    </div>
  {:else if readerPrefs.mode === 'paged'}
    <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
    <div
      class="paged"
      class:zoomed={zoom > 1}
      bind:this={pagedEl}
      onclick={clickZone}
      ondblclick={resetZoom}
      onpointerdown={onPanStart}
      onpointermove={onPanMove}
      onpointerup={onPanEnd}
      onpointercancel={onPanEnd}
    >
      {#key page}
        <div
          class="zoomwrap"
          class:fitw={readerPrefs.fit === 'width' && cur.length === 1}
          class:spread={cur.length > 1}
          bind:this={zoomEl}
          style="transform: translate({panX}px, {panY}px) scale({zoom})"
        >
          {#each displayOrder(cur, readerPrefs.rtl) as pi (pi)}
            <img class="one" src={pages[pi].src} alt="Page {pi + 1}" draggable="false" />
          {/each}
        </div>
      {/key}
    </div>
  {:else}
    <div class="web" bind:this={scroller} onscroll={onScroll} style="--gap: {readerPrefs.gap}px">
      {#each pages as p, i}
        <img
          class="pg"
          src={p.src}
          alt="Page {i + 1}"
          loading={i <= restoreTo || i < 4 ? 'eager' : 'lazy'}
          draggable="false"
          onload={settle}
          onerror={settle}
        />
      {/each}
      <div class="endcap">
        <p class="dim">End of {chapter.name}</p>
        <button class="btn primary" onclick={nextChapter} disabled={index === 0}>Next chapter <Icon name="forward" size={16} /></button>
      </div>
    </div>
  {/if}
  <div class="bar" style="width: {pages.length ? ((page + 1) / pages.length) * 100 : 0}%"></div>
</div>

<style>
  .reader { animation: fade 0.25s var(--ease); position: fixed; inset: 40px 0 0 0; z-index: 60; background: oklch(0.1 0.01 var(--hue)); display: flex; flex-direction: column; }
  .top {
    position: absolute; z-index: 3; left: 0; right: 0; top: 0; display: flex; align-items: center; gap: var(--s3); padding: var(--s3) var(--s4);
    background: linear-gradient(oklch(0.1 0.01 var(--hue) / 0.92), oklch(0.1 0.01 var(--hue) / 0));
    transition: opacity 0.2s, transform 0.2s;
  }
  .top.hide { opacity: 0; transform: translateY(-8px); pointer-events: none; }
  .top.hide:focus-within { opacity: 1; transform: none; pointer-events: auto; }
  .titles { display: grid; margin-right: auto; min-width: 0; }
  .titles strong, .titles span { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .count { color: var(--dim); font-size: 0.85rem; }
  .zoom { display: flex; align-items: center; gap: var(--s1); }
  .gap { display: flex; align-items: center; gap: var(--s2); color: var(--dim); font-size: 0.85rem; }
  .gap input { width: 110px; }
  .paged { flex: 1; display: flex; align-items: center; justify-content: center; overflow: auto; cursor: pointer; }
  .paged.zoomed { overflow: hidden; cursor: grab; touch-action: none; }
  .paged.zoomed:active { cursor: grabbing; }
  .paged:has(.zoomwrap.fitw) { align-items: flex-start; }
  .zoomwrap { display: flex; align-items: center; justify-content: center; max-width: 100%; max-height: 100%; transform-origin: center center; }
  .zoomwrap.fitw { width: 100%; max-width: 980px; margin: 0 auto; }
  .one { max-width: 100%; max-height: 100vh; object-fit: contain; display: block; }
  .zoomwrap.fitw .one { width: 100%; max-height: none; }
  .zoomwrap.spread .one { max-width: 50%; }
  .web { flex: 1; overflow-y: auto; display: flex; flex-direction: column; align-items: center; gap: var(--gap); }
  .pg { width: 100%; max-width: 900px; display: block; }
  .endcap { display: grid; justify-items: center; gap: var(--s3); padding: var(--s6); }
  .state { flex: 1; display: grid; place-content: center; justify-items: center; gap: var(--s3); color: var(--dim); }
  .box { width: 220px; height: 320px; }
  .bar { position: absolute; left: 0; bottom: 0; height: 3px; background: var(--accent); transition: width 0.15s; z-index: 3; }
</style>
