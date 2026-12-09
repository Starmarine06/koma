<script lang="ts">
  import * as api from './api'
  import Icon from './Icon.svelte'
  import { session } from './session.svelte'
  import { activity } from './activity.svelte'
  import { buildRecap, yearsWith, monthName, type RawEntry, type Recap } from './recap'
  import { toast } from './toast.svelte'
  import { errText } from './util'
  import { onMount } from 'svelte'

  let entries = $state<RawEntry[]>([])
  let loading = $state(true)
  let failed = $state('')
  let year = $state(new Date().getFullYear())
  let playing = $state(false)
  let slide = $state(0)
  let box: HTMLElement | undefined = $state()

  async function load() {
    loading = true
    failed = ''
    try {
      if (session.user) {
        const [a, m] = await Promise.all([api.wrappedLists(session.user.id, 'anime'), api.wrappedLists(session.user.id, 'manga')])
        entries = [...a, ...m] as RawEntry[]
      }
    } catch (e) { failed = errText(e) }
    loading = false
  }
  // years whose recap has been watched to the end. Past ones drop off the list on the next visit (not mid-watch).
  let seen: number[] = []
  let gone = $state<number[]>([])
  async function loadSeen() {
    try { seen = JSON.parse((await api.settingGet('recap_seen')) || '[]').filter((y: unknown) => typeof y === 'number') } catch { seen = [] }
    gone = [...seen]
  }
  function markSeen(y: number) {
    if (seen.includes(y)) return
    seen = [...seen, y]
    api.settingSet('recap_seen', JSON.stringify(seen)).catch(() => {})
  }
  onMount(() => { loadSeen(); load() })

  const years = $derived.by(() => {
    const now = new Date().getFullYear()
    // this year always stays; an earlier year stays until its recap has been watched through
    const ys = yearsWith(entries, activity.items).filter((y) => y >= now || !gone.includes(y))
    return ys.includes(now) ? ys : [now, ...ys]
  })
  $effect(() => { if (!years.includes(year)) year = years[0] })
  // a year's recap opens on 1 December and can be watched any time until the year ends; earlier years stay available
  const today = new Date()
  const unlocked = $derived(year < today.getFullYear() || (year === today.getFullYear() && today.getMonth() === 11))
  const daysToOpen = $derived(Math.max(1, Math.ceil((new Date(year, 11, 1).getTime() - today.getTime()) / 86_400_000)))
  const r = $derived<Recap>(buildRecap(year, entries, $state.snapshot(activity.items)))

  type Slide = { id: string; tone: number }
  const slides = $derived.by((): Slide[] => {
    if (r.empty) return []
    const s: Slide[] = [{ id: 'intro', tone: 0 }, { id: 'hours', tone: 1 }]
    if (r.topShows.length) s.push({ id: 'top', tone: 2 }, { id: 'list', tone: 3 })
    if (r.genres.length) s.push({ id: 'genres', tone: 4 })
    if (r.busiestMonth !== null) s.push({ id: 'months', tone: 5 })
    if (r.busiestDay) s.push({ id: 'day', tone: 6 })
    if (r.studios.length) s.push({ id: 'studio', tone: 2 })
    if (r.chapters > 0) s.push({ id: 'manga', tone: 3 })
    s.push({ id: 'persona', tone: 1 }, { id: 'share', tone: 0 })
    return s
  })

  const SLIDE_MS = 7000
  let timer: number | undefined
  $effect(() => {
    clearTimeout(timer)
    if (!playing) return
    slide
    // the last slide holds: it has buttons to press
    if (slide < slides.length - 1) timer = window.setTimeout(next, SLIDE_MS)
    return () => clearTimeout(timer)
  })
  // reaching the last slide counts as having watched it
  $effect(() => { if (playing && unlocked && slides.length && slide === slides.length - 1) markSeen(year) })
  function start() { slide = 0; playing = true; queueMicrotask(() => box?.focus()) }
  function next() { if (slide < slides.length - 1) slide++ }
  function prev() { if (slide > 0) slide-- }
  function stop() { playing = false }
  function key(e: KeyboardEvent) {
    if (e.key === 'Escape') { e.stopPropagation(); stop() }
    else if (e.key === 'ArrowRight' || e.key === ' ') { e.preventDefault(); next() }
    else if (e.key === 'ArrowLeft') { e.preventDefault(); prev() }
  }
  function tap(e: MouseEvent) {
    if ((e.target as HTMLElement).closest('button, a')) return
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect()
    if (e.clientX - rect.left < rect.width * 0.3) prev(); else next()
  }

  const fmt = (n: number) => n.toLocaleString()
  const days = $derived(Math.round((r.minutes / 60 / 24) * 10) / 10)
  const maxMonth = $derived(Math.max(1, ...r.months))
  const unit = $derived(r.hours >= 24 ? `${days} full days` : `${fmt(r.episodes)} episodes`)
  const note = $derived(r.estimated > 0
    ? `${fmt(r.logged)} of ${fmt(r.logged + r.estimated)} counted by Koma as you watched; the rest comes from the dates on your AniList.`
    : '')

  // ---- share card ----
  function drawCard(): HTMLCanvasElement {
    const W = 1080, H = 1350
    const c = document.createElement('canvas')
    c.width = W; c.height = H
    const g = c.getContext('2d')!
    const css = getComputedStyle(document.documentElement)
    const accent = css.getPropertyValue('--accent').trim() || '#2ee6c8'
    g.fillStyle = '#0e1517'; g.fillRect(0, 0, W, H)
    // the panel motif from the logo, loud and cropped
    g.fillStyle = accent; g.globalAlpha = 0.16
    g.beginPath(); g.roundRect(620, -60, 520, 520, 60); g.fill()
    g.globalAlpha = 0.08; g.beginPath(); g.roundRect(-80, 900, 560, 560, 60); g.fill()
    g.globalAlpha = 1
    g.fillStyle = '#e9f8f5'; g.textBaseline = 'alphabetic'
    g.font = '600 40px system-ui, sans-serif'; g.fillStyle = accent
    g.fillText(`KOMA RECAP ${r.year}`, 80, 130)
    g.fillStyle = '#e9f8f5'
    g.font = '800 200px system-ui, sans-serif'
    g.fillText(r.hours >= 1 ? fmt(Math.round(r.hours)) : '0', 80, 360)
    g.font = '500 48px system-ui, sans-serif'; g.fillStyle = '#a9c4c0'
    g.fillText(`hours of anime · ${fmt(r.episodes)} episodes${r.chapters ? ` · ${fmt(r.chapters)} chapters` : ''}`, 80, 430)
    g.fillStyle = accent; g.font = '700 38px system-ui, sans-serif'; g.fillText('TOP SHOWS', 80, 560)
    g.fillStyle = '#e9f8f5'; g.font = '600 50px system-ui, sans-serif'
    r.topShows.slice(0, 5).forEach((s, i) => {
      let t = s.title
      while (g.measureText(`${i + 1}  ${t}`).width > 920 && t.length > 4) t = t.slice(0, -2)
      g.fillText(`${i + 1}  ${t === s.title ? t : t + '…'}`, 80, 640 + i * 78)
    })
    const y = 1080
    g.fillStyle = accent; g.font = '700 38px system-ui, sans-serif'; g.fillText('TOP GENRE', 80, y)
    g.fillStyle = '#e9f8f5'; g.font = '700 64px system-ui, sans-serif'; g.fillText(r.genres[0]?.name ?? 'Everything', 80, y + 76)
    g.fillStyle = accent; g.font = '700 38px system-ui, sans-serif'; g.fillText('YOU ARE', 560, y)
    g.fillStyle = '#e9f8f5'; g.font = '700 50px system-ui, sans-serif'; g.fillText(r.persona.name, 560, y + 76)
    g.fillStyle = '#6f8c88'; g.font = '500 32px system-ui, sans-serif'; g.fillText('made with Koma', 80, 1290)
    return c
  }
  const blob = () => new Promise<Blob>((res, rej) => drawCard().toBlob((b) => (b ? res(b) : rej(new Error('Couldn’t draw the card'))), 'image/png'))
  async function copyCard() {
    try {
      await navigator.clipboard.write([new ClipboardItem({ 'image/png': await blob() })])
      toast('Recap card copied. Paste it anywhere.', 'ok', 3000)
    } catch (e) { toast('Couldn’t copy: ' + errText(e), 'error') }
  }
  async function saveCard() {
    try {
      const bytes = Array.from(new Uint8Array(await (await blob()).arrayBuffer()))
      const path = await api.savePng(`koma-recap-${r.year}.png`, bytes)
      toast('Saved to ' + path, 'ok', 5000)
    } catch (e) { toast('Couldn’t save: ' + errText(e), 'error') }
  }
</script>

<div class="page">
  <div class="page-head">
    <h1>Recap</h1>
    <select class="field yr" bind:value={year} aria-label="Year">{#each years as y}<option value={y}>{y}</option>{/each}</select>
  </div>

  {#if loading}
    <div class="skeleton" style="height: 14rem; border-radius: var(--radius, 12px)"></div>
  {:else if failed}
    <div class="empty panel"><Icon name="alert" size={22} /><h2>Couldn’t reach AniList</h2><p class="err selectable">{failed}</p><button class="btn" onclick={load}><Icon name="refresh" size={16} /> Try again</button></div>
  {:else if !unlocked}
    <div class="empty panel">
      <Icon name="star" size={26} />
      <h2>Your {year} recap opens on 1 December</h2>
      <p>{daysToOpen === 1 ? 'Tomorrow.' : `${daysToOpen} days to go.`} Keep watching and reading: Koma counts every episode and chapter until then.</p>
    </div>
  {:else if r.empty}
    <div class="empty">
      <h2>Nothing to recap for {year} yet</h2>
      <p>{session.user ? 'Watch or read something and it shows up here.' : 'Sign in to AniList to bring in your past years, or just watch in Koma and it starts counting.'}</p>
    </div>
  {:else}
    <section class="hero panel">
      <small class="legend">Your {r.year}</small>
      <p class="big">{fmt(Math.round(r.hours))}<span> hours</span></p>
      <p class="dim">{fmt(r.episodes)} episodes across {fmt(r.titles)} shows{r.chapters ? `, plus ${fmt(r.chapters)} chapters of manga` : ''}.</p>
      <p class="persona"><b>{r.persona.name}</b> {r.persona.line}</p>
      <div class="acts">
        <button class="btn primary" onclick={start}><Icon name="play" size={16} /> Play my recap</button>
        <button class="btn" onclick={copyCard}>Copy share card</button>
        <button class="btn ghost" onclick={saveCard}>Save as image</button>
      </div>
      {#if note}<p class="dim small">{note}</p>{/if}
    </section>
  {/if}
</div>

{#if playing && unlocked && slides.length}
  {@const s = slides[slide]}
  <div class="story tone{s.tone}" role="dialog" aria-modal="true" aria-label="{r.year} recap" tabindex="-1" bind:this={box} onkeydown={key} onclick={tap}>
    <div class="bars" aria-hidden="true">
      {#each slides as _, i}<span class:done={i < slide} class:cur={i === slide}><i style:animation-duration="{SLIDE_MS}ms" class:run={i === slide && slide < slides.length - 1}></i></span>{/each}
    </div>
    <button class="x" onclick={stop} aria-label="Close recap"><Icon name="close" size={22} /></button>

    {#key slide}
      <div class="slide">
        {#if s.id === 'intro'}
          <small>Your {r.year}</small>
          <h2>in anime<br />and manga</h2>
          <p>Let’s see what you were up to.</p>
        {:else if s.id === 'hours'}
          <small>You spent</small>
          <p class="num">{fmt(Math.round(r.hours))}</p>
          <h2>hours watching</h2>
          <p>That’s {unit}{r.hours >= 24 ? `, or ${fmt(r.episodes)} episodes` : ''}.</p>
        {:else if s.id === 'top'}
          <small>Your number one</small>
          {#if r.topShows[0].cover}<img class="cover" src={api.img(r.topShows[0].cover)} alt="" />{/if}
          <h2>{r.topShows[0].title}</h2>
          <p>{fmt(r.topShows[0].units)} episodes, about {fmt(Math.round(r.topShows[0].minutes / 60))} hours of your year.</p>
        {:else if s.id === 'list'}
          <small>Your top five</small>
          <ol class="rank">{#each r.topShows as t, i}<li style:animation-delay="{i * 120}ms"><b>{i + 1}</b><span>{t.title}</span><em>{fmt(Math.round(t.minutes / 60))}h</em></li>{/each}</ol>
        {:else if s.id === 'genres'}
          <small>What you reach for</small>
          <h2>{r.genres[0].name}</h2>
          <ul class="bars-h">{#each r.genres as g, i}<li style:animation-delay="{i * 120}ms"><span>{g.name}</span><div><i style:width="{Math.max(6, g.share * 100 / r.genres[0].share)}%"></i></div><em>{Math.round(g.share * 100)}%</em></li>{/each}</ul>
        {:else if s.id === 'months'}
          <small>Your busiest month</small>
          <h2>{monthName(r.busiestMonth!)}</h2>
          <div class="chart" aria-hidden="true">{#each r.months as m, i}<div class="col" class:peak={i === r.busiestMonth}><i style:height="{Math.max(3, (m / maxMonth) * 100)}%"></i><span>{monthName(i).slice(0, 1)}</span></div>{/each}</div>
        {:else if s.id === 'day'}
          <small>Your biggest day</small>
          <h2>{r.busiestDay!.date}</h2>
          <p>{r.busiestDay!.episodes} episodes in one day.{r.favouriteWeekday ? ` You’re a ${r.favouriteWeekday} person.` : ''}</p>
        {:else if s.id === 'studio'}
          <small>Studio you kept coming back to</small>
          <h2>{r.studios[0].name}</h2>
          <p>{Math.round(r.studios[0].share * 100)}% of your watch time.</p>
        {:else if s.id === 'manga'}
          <small>On the reading side</small>
          <p class="num">{fmt(r.chapters)}</p>
          <h2>chapters read</h2>
          {#if r.topManga[0]}<p>Most read: {r.topManga[0].title}</p>{/if}
        {:else if s.id === 'persona'}
          <small>This year you were</small>
          <h2>{r.persona.name}</h2>
          <p>{r.persona.line}</p>
          {#if r.avgScore}<p class="dim">You score about {r.avgScore}/10 on what you finish.</p>{/if}
        {:else}
          <small>That’s a wrap</small>
          <h2>Share it?</h2>
          <div class="acts">
            <button class="btn primary" onclick={copyCard}>Copy card</button>
            <button class="btn" onclick={saveCard}>Save image</button>
            <button class="btn ghost" onclick={() => (slide = 0)}><Icon name="replay" size={16} /> Replay</button>
          </div>
        {/if}
      </div>
    {/key}
  </div>
{/if}

<style>
  .yr { width: auto; min-width: 6rem; }
  .hero { padding: var(--s6, 2rem); display: grid; gap: var(--s3); max-width: 44rem; }
  .big { margin: 0; font-size: clamp(3.5rem, 9vw, 6rem); font-weight: 800; line-height: 1; letter-spacing: -0.03em; }
  .big span { font-size: 1.25rem; font-weight: 600; letter-spacing: 0; margin-left: 0.4rem; color: var(--dim, inherit); }
  .persona { margin: 0; }
  .acts { display: flex; flex-wrap: wrap; gap: var(--s3); margin-top: var(--s2); }
  .small { font-size: 0.8rem; margin: 0; }
  p { margin: 0; }

  .story { position: fixed; inset: 0; z-index: 70; display: grid; place-items: center; padding: 4rem 2rem 2rem; color: #fff; outline: none; cursor: pointer; overflow: hidden; animation: fade 0.2s; background: var(--bg, #0e1517); }
  .tone0 { background: linear-gradient(160deg, oklch(0.3 0.09 var(--hue, 190)), oklch(0.14 0.03 var(--hue, 190))); }
  .tone1 { background: linear-gradient(160deg, oklch(0.34 0.12 calc(var(--hue, 190) + 40)), oklch(0.15 0.04 var(--hue, 190))); }
  .tone2 { background: linear-gradient(160deg, oklch(0.3 0.1 calc(var(--hue, 190) - 50)), oklch(0.14 0.03 var(--hue, 190))); }
  .tone3 { background: linear-gradient(160deg, oklch(0.32 0.11 calc(var(--hue, 190) + 90)), oklch(0.14 0.03 var(--hue, 190))); }
  .tone4 { background: linear-gradient(160deg, oklch(0.3 0.1 calc(var(--hue, 190) + 150)), oklch(0.14 0.03 var(--hue, 190))); }
  .tone5 { background: linear-gradient(160deg, oklch(0.33 0.1 calc(var(--hue, 190) - 100)), oklch(0.14 0.03 var(--hue, 190))); }
  .tone6 { background: linear-gradient(160deg, oklch(0.31 0.12 calc(var(--hue, 190) + 200)), oklch(0.14 0.03 var(--hue, 190))); }
  .bars { position: absolute; top: 1rem; left: 1.5rem; right: 4rem; display: flex; gap: 6px; }
  .bars span { flex: 1; height: 4px; border-radius: 2px; background: oklch(1 0 0 / 0.25); overflow: hidden; }
  .bars span.done i { width: 100%; }
  .bars i { display: block; height: 100%; width: 0; background: #fff; }
  .bars i.run { animation: fill linear forwards; }
  .x { position: absolute; top: 0.6rem; right: 1rem; background: none; border: 0; color: inherit; cursor: pointer; padding: 0.4rem; border-radius: 50%; }
  .x:hover { background: oklch(1 0 0 / 0.15); }
  .slide { display: grid; gap: 1rem; justify-items: center; text-align: center; max-width: 36rem; width: 100%; animation: rise 0.45s var(--ease, ease-out); }
  .slide small { font-size: 0.95rem; letter-spacing: 0.12em; text-transform: uppercase; opacity: 0.8; }
  .slide h2 { margin: 0; font-size: clamp(2rem, 6vw, 3.4rem); line-height: 1.05; letter-spacing: -0.02em; }
  .slide p { font-size: 1.15rem; opacity: 0.9; }
  .num { font-size: clamp(5rem, 18vw, 9rem); font-weight: 800; line-height: 0.95; letter-spacing: -0.04em; }
  .cover { width: min(13rem, 50vw); aspect-ratio: 2/3; object-fit: cover; border-radius: 12px; box-shadow: 0 18px 50px oklch(0 0 0 / 0.5); animation: pop 0.5s var(--ease, ease-out); }
  .rank { list-style: none; margin: 0; padding: 0; display: grid; gap: 0.6rem; width: 100%; text-align: left; }
  .rank li { display: grid; grid-template-columns: 2rem 1fr auto; gap: 0.8rem; align-items: baseline; font-size: 1.2rem; animation: rise 0.45s backwards var(--ease, ease-out); }
  .rank b { font-size: 1.6rem; opacity: 0.6; }
  .rank span { font-weight: 600; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .rank em { font-style: normal; opacity: 0.7; }
  .bars-h { list-style: none; margin: 0; padding: 0; display: grid; gap: 0.7rem; width: 100%; }
  .bars-h li { display: grid; grid-template-columns: 7.5rem 1fr 3rem; gap: 0.8rem; align-items: center; text-align: left; animation: rise 0.45s backwards var(--ease, ease-out); }
  .bars-h div { height: 0.7rem; border-radius: 99px; background: oklch(1 0 0 / 0.15); overflow: hidden; }
  .bars-h i { display: block; height: 100%; background: #fff; border-radius: 99px; transform-origin: left; animation: grow 0.8s var(--ease, ease-out); }
  .bars-h em { font-style: normal; opacity: 0.7; text-align: right; }
  .chart { display: flex; align-items: end; gap: 6px; height: 9rem; width: 100%; }
  .col { flex: 1; display: grid; grid-template-rows: 1fr auto; gap: 4px; height: 100%; justify-items: center; }
  .col i { align-self: end; width: 100%; background: oklch(1 0 0 / 0.35); border-radius: 4px 4px 0 0; transform-origin: bottom; animation: growy 0.7s var(--ease, ease-out); }
  .col.peak i { background: #fff; }
  .col span { font-size: 0.75rem; opacity: 0.7; }
  .story .acts { justify-content: center; }
  @keyframes fill { to { width: 100%; } }
  @keyframes grow { from { transform: scaleX(0); } }
  @keyframes growy { from { transform: scaleY(0); } }
  @keyframes pop { from { transform: scale(0.85) rotate(-3deg); opacity: 0; } }
  @media (prefers-reduced-motion: reduce) { .story *, .story { animation: none !important; } .bars i.run { width: 100%; } }
</style>
