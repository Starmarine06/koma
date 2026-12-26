<script lang="ts">
  import { onMount } from 'svelte'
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
  let marked = new Set<number>()

  const ctx = $derived(reader.ctx!)
  const chapter = $derived(ctx.chapters[index])
  const number = $derived(chapterNumber(chapter, index, ctx.chapters.length))

  async function load(i: number) {
    loading = true
    error = ''
    pages = []
    page = 0
    try {
      const ch = ctx.chapters[i]
      const dl = ctx.media ? downloadFor(ctx.media.id, 'manga', ch.name) : undefined
      if (reader.local) {
        pages = (await api.downloadFiles(reader.local.id)).map((f) => ({ src: api.local(f) }))
      } else if (dl && dl.state === 'done') {
        pages = (await api.downloadFiles(dl.id)).map((f) => ({ src: api.local(f) }))
      } else {
        const list = await api.srcPages(ctx.sourceId, ch.url)
        pages = list.map((p) => ({ src: api.img(p.url, p.headers), headers: p.headers }))
      }
      if (pages.length === 0) error = 'This chapter has no pages.'
    } catch (e) {
      error = errText(e)
    } finally {
      loading = false
      scroller?.scrollTo({ top: 0 })
    }
  }

  $effect(() => {
    const i = index
    touch('manga', ctx?.media?.id)
    record(ctx?.media, ctx?.chapters?.[i]?.name ?? 'Chapter', 0)
    load(i)
  })

  // warm the next few images so turning a page is instant
  $effect(() => {
    for (let k = 1; k <= 3; k++) {
      const p = pages[page + k]
      if (p) new Image().src = p.src
    }
  })

  async function finishChapter() {
    if (ctx.media && !marked.has(index)) logPlayed(ctx.media, number, 0)
    if (!ctx.media || marked.has(index) || !session.user) return
    marked.add(index)
    const have = entryFor(ctx.media.id, ctx.media.kind)?.progress ?? 0
    if (number > have) {
      try {
        await setProgress(ctx.media, number, ctx.total)
        toast(`Chapter ${number} marked read on AniList`, 'ok')
      } catch (e) { toast('Couldn’t sync progress: ' + errText(e), 'error') }
    }
  }

  function step(d: number) {
    if (readerPrefs.mode === 'webtoon') { scroller?.scrollBy({ top: d * (scroller.clientHeight * 0.85), behavior: 'smooth' }); return }
    const n = page + d
    if (n >= pages.length) { finishChapter(); nextChapter(); return }
    if (n < 0) { prevChapter(); return }
    page = n
    if (n === pages.length - 1) finishChapter()
  }
  // chapters are listed newest first
  const nextChapter = () => { if (index > 0) index -= 1; else toast('That was the last chapter.', 'info') }
  const prevChapter = () => { if (index < ctx.chapters.length - 1) index += 1 }

  function onKey(e: KeyboardEvent) {
    wake() // keyboard use brings the top bar back, so its buttons are never invisible while focused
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
      case 'r-mode': toggleMode(); break
      case 'r-first': page = 0; break
      case 'r-last': page = Math.max(0, pages.length - 1); break
    }
  }

  function toggleMode() {
    readerPrefs.mode = readerPrefs.mode === 'paged' ? 'webtoon' : 'paged'
    saveReaderPrefs()
  }
  function wake() {
    bar = true
    clearTimeout(barTimer)
    barTimer = window.setTimeout(() => (bar = false), 2600)
  }
  function onScroll() {
    if (!scroller) return
    const imgs = scroller.querySelectorAll<HTMLImageElement>('img.pg')
    const mid = scroller.scrollTop + scroller.clientHeight / 2
    let at = 0
    imgs.forEach((im, i) => { if (im.offsetTop <= mid) at = i })
    page = at
    if (scroller.scrollTop + scroller.clientHeight >= scroller.scrollHeight - 80) finishChapter()
  }
  function clickZone(e: MouseEvent) {
    if (readerPrefs.mode === 'webtoon') return
    const x = e.clientX / window.innerWidth
    if (x < 0.33) step(readerPrefs.rtl ? 1 : -1)
    else if (x > 0.67) step(readerPrefs.rtl ? -1 : 1)
  }
  $effect(() => { wake(); return () => clearTimeout(barTimer) })

  // focus moves into the reader and goes back to whatever opened it; Tab stays inside while it is open
  let dialog: HTMLDivElement | undefined = $state()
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
    <span class="legend count">{pages.length ? `${page + 1} / ${pages.length}` : ''}</span>
    <div class="seg">
      <button class:on={readerPrefs.mode === 'paged'} aria-pressed={readerPrefs.mode === 'paged'} onclick={() => { readerPrefs.mode = 'paged'; saveReaderPrefs() }}>Paged</button>
      <button class:on={readerPrefs.mode === 'webtoon'} aria-pressed={readerPrefs.mode === 'webtoon'} onclick={() => { readerPrefs.mode = 'webtoon'; saveReaderPrefs() }}>Webtoon</button>
    </div>
    {#if readerPrefs.mode === 'paged'}
      <button class="btn" onclick={() => { readerPrefs.fit = readerPrefs.fit === 'height' ? 'width' : 'height'; saveReaderPrefs() }} title="Fit">
        Fit {readerPrefs.fit}
      </button>
      <button class="btn" class:primary={readerPrefs.rtl} onclick={() => { readerPrefs.rtl = !readerPrefs.rtl; saveReaderPrefs() }} title="Right to left">RTL</button>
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
    <div class="paged" onclick={clickZone}>
      {#key page}
        <img class="one" class:fitw={readerPrefs.fit === 'width'} src={pages[page].src} alt="Page {page + 1}" draggable="false" />
      {/key}
    </div>
  {:else}
    <div class="web" bind:this={scroller} onscroll={onScroll} style="--gap: {readerPrefs.gap}px">
      {#each pages as p, i}
        <img class="pg" src={p.src} alt="Page {i + 1}" loading={i < 4 ? 'eager' : 'lazy'} draggable="false" />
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
  .paged { flex: 1; display: grid; place-items: center; overflow: auto; cursor: pointer; }
  .one { max-width: 100%; max-height: 100vh; object-fit: contain; display: block; }
  .one.fitw { max-height: none; width: 100%; max-width: 980px; margin: 0 auto; align-self: start; }
  .paged:has(.fitw) { place-items: start center; }
  .web { flex: 1; overflow-y: auto; display: flex; flex-direction: column; align-items: center; gap: var(--gap); }
  .pg { width: 100%; max-width: 900px; display: block; }
  .endcap { display: grid; justify-items: center; gap: var(--s3); padding: var(--s6); }
  .state { flex: 1; display: grid; place-content: center; justify-items: center; gap: var(--s3); color: var(--dim); }
  .box { width: 220px; height: 320px; }
  .bar { position: absolute; left: 0; bottom: 0; height: 3px; background: var(--accent); transition: width 0.15s; z-index: 3; }
</style>
