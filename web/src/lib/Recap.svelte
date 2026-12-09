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

  // ---- share card: a manga page, drawn on a canvas ----
  const INK = '#15110f', PAPER = '#f5f0e6'
  const DISPLAY = 'Impact, "Arial Black", system-ui, sans-serif'
  function drawCard(): HTMLCanvasElement {
    const W = 1080, H = 1350, B = 10 // page size and panel border
    const c = document.createElement('canvas')
    c.width = W; c.height = H
    const g = c.getContext('2d')!
    const css = getComputedStyle(document.documentElement)
    const hue = Number(css.getPropertyValue('--hue')) || 195
    const spot = `oklch(0.84 0.15 ${hue})`
    const spot2 = `oklch(0.8 0.16 ${(hue + 150) % 360})`

    const fit = (text: string, max: number, size: number, weight = '', family = DISPLAY) => {
      let s = size
      g.font = `${weight} ${s}px ${family}`
      while (g.measureText(text).width > max && s > 14) { s -= 2; g.font = `${weight} ${s}px ${family}` }
      return s
    }
    const panel = (x: number, y: number, w: number, h: number, fill = PAPER, skew = 0) => {
      g.save()
      g.beginPath()
      g.moveTo(x + skew, y); g.lineTo(x + w, y); g.lineTo(x + w - skew, y + h); g.lineTo(x, y + h); g.closePath()
      g.fillStyle = fill; g.fill()
      g.lineWidth = B; g.strokeStyle = INK; g.lineJoin = 'miter'; g.stroke()
      g.restore()
    }
    const dots = (x: number, y: number, w: number, h: number, step = 14, r = 3.2, fade: 'right' | 'bottom' | 'none' = 'none') => {
      g.save(); g.beginPath(); g.rect(x, y, w, h); g.clip(); g.fillStyle = INK
      for (let yy = y, row = 0; yy < y + h; yy += step, row++) {
        for (let xx = x + (row % 2 ? step / 2 : 0); xx < x + w; xx += step) {
          const t = fade === 'right' ? (xx - x) / w : fade === 'bottom' ? (yy - y) / h : 0.5
          const rr = r * (fade === 'none' ? 1 : 0.15 + t)
          g.beginPath(); g.arc(xx, yy, rr, 0, Math.PI * 2); g.fill()
        }
      }
      g.restore()
    }
    const burst = (cx: number, cy: number, x: number, y: number, w: number, h: number, rays = 70) => {
      g.save(); g.beginPath(); g.rect(x, y, w, h); g.clip(); g.fillStyle = INK
      for (let i = 0; i < rays; i++) {
        const a = (i / rays) * Math.PI * 2, d = Math.PI / rays * 0.55
        g.beginPath(); g.moveTo(cx + Math.cos(a - d) * 900, cy + Math.sin(a - d) * 900); g.lineTo(cx + Math.cos(a + d) * 900, cy + Math.sin(a + d) * 900)
        g.lineTo(cx + Math.cos(a) * 190, cy + Math.sin(a) * 190); g.closePath(); g.fill()
      }
      g.restore()
    }
    const text = (t: string, x: number, y: number, size: number, color = INK, weight = '', family = DISPLAY, align: CanvasTextAlign = 'left') => {
      g.font = `${weight} ${size}px ${family}`; g.fillStyle = color; g.textAlign = align; g.fillText(t, x, y)
    }
    const outlined = (t: string, x: number, y: number, size: number, fill: string, align: CanvasTextAlign = 'left') => {
      g.font = `${size}px ${DISPLAY}`; g.textAlign = align; g.lineJoin = 'round'
      g.lineWidth = size * 0.16; g.strokeStyle = INK; g.strokeText(t, x, y); g.fillStyle = fill; g.fillText(t, x, y)
    }

    g.fillStyle = PAPER; g.fillRect(0, 0, W, H)
    const M = 36 // page margin, then 18px gutters

    // panel 1: the big number, with a speed-line burst
    panel(M, M, W - 2 * M, 470, PAPER)
    burst(W * 0.5, M + 250, M + B / 2, M + B / 2, W - 2 * M - B, 470 - B, 64)
    g.save(); g.beginPath(); g.ellipse(W / 2, M + 250, 360, 190, 0, 0, Math.PI * 2); g.fillStyle = PAPER; g.fill(); g.restore()
    const hrs = fmt(Math.round(r.hours))
    const s1 = fit(hrs, 520, 270)
    outlined(hrs, W / 2, M + 330, s1, spot, 'center')
    text(`HOURS OF ANIME IN ${r.year}`, W / 2, M + 395, 40, INK, '', DISPLAY, 'center')
    g.save(); g.translate(W - M - 120, M + 90); g.rotate(0.2); outlined('DON!', 0, 0, 88, spot2, 'center'); g.restore()
    // caption box
    g.fillStyle = PAPER; g.fillRect(M + 24, M + 24, 330, 56); g.lineWidth = 6; g.strokeStyle = INK; g.strokeRect(M + 24, M + 24, 330, 56)
    text('KOMA RECAP', M + 44, M + 64, 34)

    // panel 2: the top five as slanted strips
    const y2 = M + 470 + 18
    panel(M, y2, W - 2 * M, 440, PAPER)
    dots(M + B / 2, y2 + B / 2, W - 2 * M - B, 440 - B, 16, 3, 'right')
    r.topShows.slice(0, 5).forEach((t, i) => {
      const sy = y2 + 24 + i * 80
      panel(M + 28, sy, W - 2 * M - 56, 64, PAPER, 14)
      g.fillStyle = i === 0 ? spot : INK
      g.fillRect(M + 28 + 6, sy + 5, 64, 54)
      text(String(i + 1), M + 28 + 38, sy + 46, 44, i === 0 ? INK : PAPER, '', DISPLAY, 'center')
      const label = t.title
      const fs = fit(label, W - 2 * M - 56 - 200, 34, 'bold', 'system-ui, sans-serif')
      text(label, M + 28 + 90, sy + 43, fs, INK, 'bold', 'system-ui, sans-serif')
      text(`${fmt(Math.round(t.minutes / 60))}H`, W - M - 28 - 22, sy + 43, 32, INK, '', DISPLAY, 'right')
    })

    // panel 3 and 4: favourite genre, and who you are
    const y3 = y2 + 440 + 18
    const h3 = H - M - y3
    const wL = (W - 2 * M - 18) * 0.46
    panel(M, y3, wL, h3, spot)
    text('TOP GENRE', M + 28, y3 + 52, 34)
    const gname = (r.genres[0]?.name ?? 'Everything').toUpperCase()
    const gs = fit(gname, wL - 56, 84)
    text(gname, M + 28, y3 + 150, gs)
    text(`${r.genres[0] ? Math.round(r.genres[0].share * 100) : 0}% OF YOUR TIME`, M + 28, y3 + 200, 30)
    text(`${fmt(r.episodes)} EPISODES${r.chapters ? ` · ${fmt(r.chapters)} CH` : ''}`, M + 28, y3 + h3 - 28, 28)
    const xR = M + wL + 18
    const wR = W - M - xR
    panel(xR, y3, wR, h3, PAPER)
    text('THIS YEAR YOU WERE', xR + 28, y3 + 52, 32)
    const pn = r.persona.name.replace(/^The /, 'THE ').toUpperCase()
    const ps = fit(pn, wR - 56, 70)
    text(pn, xR + 28, y3 + 132, ps)
    g.font = `500 30px system-ui, sans-serif`
    // the line, wrapped
    const words = r.persona.line.split(' '); let line = '', ly = y3 + 190
    for (const w of words) {
      if (g.measureText(line + w).width > wR - 56) { text(line, xR + 28, ly, 30, INK, '500', 'system-ui, sans-serif'); line = ''; ly += 38 }
      line += w + ' '
    }
    text(line, xR + 28, ly, 30, INK, '500', 'system-ui, sans-serif')
    text('TO BE CONTINUED…', W - M - 24, y3 + h3 - 26, 30, INK, '', DISPLAY, 'right')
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
  /** Big names shrink as they get longer so they stay inside their panel. */
  const big = (t: string) => `font-size: ${t.length <= 7 ? 19 : t.length <= 10 ? 15 : t.length <= 15 ? 11 : 8.5}cqw`
  const sfx = ['DON!', 'ZUUN!', 'BAAN!', 'DOKI!', 'GOGOGO', 'KYAA!']
</script>

<div class="page recap">
  <div class="page-head">
    <h1>Recap</h1>
    <select class="field yr" bind:value={year} aria-label="Year">{#each years as y}<option value={y}>{y}</option>{/each}</select>
  </div>

  {#if loading}
    <div class="skeleton" style="height: 18rem; max-width: 40rem; border-radius: 6px"></div>
  {:else if failed}
    <div class="empty panel"><Icon name="alert" size={22} /><h2>Couldn’t reach AniList</h2><p class="err selectable">{failed}</p><button class="btn" onclick={load}><Icon name="refresh" size={16} /> Try again</button></div>
  {:else if !unlocked}
    <section class="cover locked">
      <div class="rays" aria-hidden="true"></div>
      <div class="cap">Next chapter</div>
      <h2 class="title"><span>{year}</span> recap</h2>
      <p class="line">Opens on 1 December. {daysToOpen === 1 ? 'Tomorrow.' : `${daysToOpen} days to go.`}</p>
      <p class="sub">Keep watching and reading. Koma counts every episode and chapter until then.</p>
      <b class="sfx" aria-hidden="true">…</b>
    </section>
  {:else if r.empty}
    <div class="empty">
      <h2>Nothing to recap for {year} yet</h2>
      <p>{session.user ? 'Watch or read something and it shows up here.' : 'Sign in to AniList to bring in your past years, or just watch in Koma and it starts counting.'}</p>
    </div>
  {:else}
    <section class="cover">
      <div class="rays" aria-hidden="true"></div>
      <div class="cap">Koma Recap · {r.year}</div>
      <div class="hero-num"><span class="n">{fmt(Math.round(r.hours))}</span><span class="u">hours</span></div>
      <b class="sfx" aria-hidden="true">DON!</b>
      <div class="strip">
        <div><b>{fmt(r.episodes)}</b><span>episodes</span></div>
        <div><b>{fmt(r.titles)}</b><span>shows</span></div>
        {#if r.chapters}<div><b>{fmt(r.chapters)}</b><span>chapters</span></div>{:else if r.completed}<div><b>{fmt(r.completed)}</b><span>finished</span></div>{/if}
      </div>
      <p class="persona"><b>{r.persona.name}.</b> {r.persona.line}</p>
      <div class="acts">
        <button class="btn go" onclick={start}><Icon name="play" size={16} /> Read my recap</button>
        <button class="btn" onclick={copyCard}>Copy share card</button>
        <button class="btn ghost" onclick={saveCard}>Save as image</button>
      </div>
      {#if note}<p class="foot">{note}</p>{/if}
    </section>
  {/if}
</div>

{#if playing && unlocked && slides.length}
  {@const s = slides[slide]}
  {@const pop = sfx[slide % sfx.length]}
  <div class="story" role="dialog" aria-modal="true" aria-label="{r.year} recap" tabindex="-1" bind:this={box} onkeydown={key} onclick={tap}>
    <div class="bars" aria-hidden="true">
      {#each slides as _, i}<span class:done={i < slide}><i style:animation-duration="{SLIDE_MS}ms" class:run={i === slide && slide < slides.length - 1}></i></span>{/each}
    </div>
    <button class="x" onclick={stop} aria-label="Close recap"><Icon name="close" size={22} /></button>
    <div class="folio" aria-hidden="true">{slide + 1}/{slides.length}</div>

    {#key slide}
      <div class="sheet t{s.tone % 3}">
        {#if s.id === 'intro'}
          <div class="pn full burst" style="--d:0ms">
            <div class="rays" aria-hidden="true"></div>
            <div class="plate">
              <small>Chapter {r.year}</small>
              <h2><span class="yr-big">{r.year}</span><span class="in">in anime{r.chapters ? ' & manga' : ''}</span></h2>
            </div>
            <img class="seal" src="/favicon.svg" alt="" />
          </div>
          <div class="cap-box" style="--d:350ms">Let’s see what you were up to.</div>
        {:else if s.id === 'hours'}
          <div class="pn full burst" style="--d:0ms">
            <div class="rays" aria-hidden="true"></div>
            <div class="plate center">
              <span class="num">{fmt(Math.round(r.hours))}</span>
              <span class="cap-line">hours watching</span>
            </div>
            <b class="sfx">{pop}</b>
          </div>
          <div class="cap-box" style="--d:350ms">That’s {unit}.{r.hours >= 24 ? ` ${fmt(r.episodes)} episodes.` : ''}</div>
        {:else if s.id === 'top'}
          <div class="pn tall tone" style="--d:0ms">
            <div class="dots" aria-hidden="true"></div>
            {#if r.topShows[0].cover}<img class="poster" src={api.img(r.topShows[0].cover)} alt="" />{/if}
            <div class="tag">No. 1</div>
          </div>
          <div class="pn bubble-panel" style="--d:300ms">
            <div class="bubble"><b>{r.topShows[0].title}</b></div>
            <p class="meta">{fmt(r.topShows[0].units)} episodes. About {fmt(Math.round(r.topShows[0].minutes / 60))} hours of your year.</p>
          </div>
        {:else if s.id === 'list'}
          <div class="cap-box top" style="--d:0ms">Your top five</div>
          <ol class="strips">{#each r.topShows as t, i}<li style:--d="{120 + i * 110}ms" class:first={i === 0}><b>{i + 1}</b><span>{t.title}</span><em>{fmt(Math.round(t.minutes / 60))}h</em></li>{/each}</ol>
        {:else if s.id === 'genres'}
          <div class="cap-box top" style="--d:0ms">What you reach for</div>
          <div class="pn wide tone" style="--d:150ms"><div class="dots" aria-hidden="true"></div><h2 class="giant" style={big(r.genres[0].name)}>{r.genres[0].name}</h2></div>
          <ul class="meters">{#each r.genres as g, i}<li style:--d="{300 + i * 100}ms"><span>{g.name}</span><div><i style:width="{Math.max(6, g.share * 100 / r.genres[0].share)}%"></i></div><em>{Math.round(g.share * 100)}%</em></li>{/each}</ul>
        {:else if s.id === 'months'}
          <div class="cap-box top" style="--d:0ms">Your busiest month</div>
          <div class="pn wide short" style="--d:150ms"><h2 class="giant" style={big(monthName(r.busiestMonth!))}>{monthName(r.busiestMonth!)}</h2></div>
          <div class="pn chart" style="--d:300ms" aria-hidden="true">{#each r.months as m, i}<div class="col" class:peak={i === r.busiestMonth}><i style:height="{Math.max(4, (m / maxMonth) * 100)}%"></i><span>{monthName(i).slice(0, 1)}</span></div>{/each}</div>
        {:else if s.id === 'day'}
          <div class="pn full burst" style="--d:0ms">
            <div class="rays" aria-hidden="true"></div>
            <div class="plate center"><span class="cap-line">Your biggest day</span><span class="num mid">{r.busiestDay!.date}</span></div>
            <b class="sfx">{pop}</b>
          </div>
          <div class="cap-box" style="--d:350ms">{r.busiestDay!.episodes} episodes in one day.{r.favouriteWeekday ? ` You’re a ${r.favouriteWeekday} person.` : ''}</div>
        {:else if s.id === 'studio'}
          <div class="cap-box top" style="--d:0ms">The studio you kept coming back to</div>
          <div class="pn wide tone" style="--d:150ms"><div class="dots" aria-hidden="true"></div><h2 class="giant" style={big(r.studios[0].name)}>{r.studios[0].name}</h2></div>
          <div class="cap-box" style="--d:350ms">{Math.round(r.studios[0].share * 100)}% of your watch time.</div>
        {:else if s.id === 'manga'}
          <div class="pn full burst" style="--d:0ms">
            <div class="rays" aria-hidden="true"></div>
            <div class="plate center"><span class="num">{fmt(r.chapters)}</span><span class="cap-line">chapters read</span></div>
          </div>
          {#if r.topManga[0]}<div class="cap-box" style="--d:350ms">Most read: {r.topManga[0].title}</div>{/if}
        {:else if s.id === 'persona'}
          <div class="cap-box top" style="--d:0ms">Character profile</div>
          <div class="pn wide tone" style="--d:150ms"><div class="dots" aria-hidden="true"></div><h2 class="giant" style={big(r.persona.name)}>{r.persona.name}</h2></div>
          <div class="pn bubble-panel" style="--d:300ms"><div class="bubble"><b>{r.persona.line}</b></div></div>
          <ul class="stats" style="--d:450ms">
            <li><span>Hours</span><b>{fmt(Math.round(r.hours))}</b></li>
            <li><span>Shows</span><b>{fmt(r.titles)}</b></li>
            <li><span>Finished</span><b>{fmt(r.completed)}</b></li>
            {#if r.avgScore}<li><span>Avg score</span><b>{r.avgScore}/10</b></li>{/if}
          </ul>
        {:else}
          <div class="pn full burst end" style="--d:0ms">
            <div class="rays" aria-hidden="true"></div>
            <div class="plate center"><h2 class="giant">To be<br />continued…</h2></div>
          </div>
          <div class="acts" style="--d:350ms">
            <button class="btn go" onclick={copyCard}>Copy card</button>
            <button class="btn" onclick={saveCard}>Save image</button>
            <button class="btn ghost" onclick={() => (slide = 0)}><Icon name="replay" size={16} /> Read again</button>
          </div>
        {/if}
      </div>
    {/key}
  </div>
{/if}

<style>
  /* One ink, one paper, a spot colour from the user's accent. Sizes inside a page use cqw so a page scales as a whole. */
  .recap, .story { --ink: #15110f; --paper: #f5f0e6; --spot: oklch(0.84 0.15 var(--hue, 195)); --spot2: oklch(0.8 0.16 calc(var(--hue, 195) + 150)); --display: Impact, 'Arial Black', system-ui, sans-serif; }
  p { margin: 0; }
  .yr { width: auto; min-width: 6rem; }

  /* ---- the recap page: a magazine cover ---- */
  .cover { position: relative; max-width: 46rem; padding: 1.6rem 1.8rem 1.4rem; background: var(--paper); color: var(--ink); border: 5px solid var(--ink); box-shadow: 8px 8px 0 var(--spot); overflow: hidden; display: grid; gap: 1rem; }
  .cover > * { position: relative; z-index: 1; }
  .rays { position: absolute !important; inset: -40%; z-index: 0 !important; background: repeating-conic-gradient(from 0deg at 50% 50%, var(--ink) 0 1.1deg, transparent 1.1deg 5deg); -webkit-mask-image: radial-gradient(circle at 50% 50%, transparent 22%, #000 62%); mask-image: radial-gradient(circle at 50% 50%, transparent 22%, #000 62%); opacity: 0.9; }
  .cover .rays { inset: -60% -20%; opacity: 0.16; }
  .cap { justify-self: start; background: var(--paper); border: 4px solid var(--ink); padding: 0.25rem 0.7rem; font-family: var(--display); font-size: 1.05rem; letter-spacing: 0.08em; text-transform: uppercase; }
  .hero-num { display: flex; align-items: baseline; gap: 0.7rem; }
  .hero-num .n { font-family: var(--display); font-size: clamp(5rem, 15vw, 9.5rem); line-height: 0.9; color: var(--spot); -webkit-text-stroke: 5px var(--ink); paint-order: stroke fill; text-shadow: 6px 6px 0 var(--ink); }
  .hero-num .u { font-family: var(--display); font-size: 1.9rem; text-transform: uppercase; }
  .sfx { position: absolute !important; right: 1.2rem; top: 3.2rem; font-family: var(--display); font-size: 3.2rem; color: var(--spot2); -webkit-text-stroke: 3px var(--ink); paint-order: stroke fill; transform: rotate(9deg); letter-spacing: 0.02em; }
  .strip { display: grid; grid-auto-flow: column; grid-auto-columns: 1fr; gap: 0.7rem; }
  .strip div { border: 4px solid var(--ink); padding: 0.5rem 0.7rem; display: grid; background: var(--paper); transform: skewX(-4deg); }
  .strip b { font-family: var(--display); font-size: 1.9rem; font-weight: 400; line-height: 1.1; }
  .strip span { font-size: 0.8rem; text-transform: uppercase; letter-spacing: 0.1em; font-weight: 700; }
  .cover .persona { font-size: 1.05rem; }
  .cover .persona b { font-family: var(--display); font-weight: 400; text-transform: uppercase; letter-spacing: 0.03em; }
  .acts { display: flex; flex-wrap: wrap; gap: 0.7rem; }
  .cover .btn { background: var(--paper); color: var(--ink); border: 4px solid var(--ink); border-radius: 0; font-weight: 800; text-transform: uppercase; letter-spacing: 0.04em; box-shadow: 4px 4px 0 var(--ink); }
  .cover .btn:hover { transform: translate(-2px, -2px); box-shadow: 6px 6px 0 var(--ink); }
  .cover .btn:active { transform: translate(3px, 3px); box-shadow: 1px 1px 0 var(--ink); }
  .cover .btn.go { background: var(--spot); }
  .foot { font-size: 0.78rem; opacity: 0.7; }
  .locked { text-align: left; }
  .locked .title { margin: 0; font-family: var(--display); font-weight: 400; font-size: clamp(2.6rem, 8vw, 4.6rem); text-transform: uppercase; line-height: 0.95; }
  .locked .title span { color: var(--spot); -webkit-text-stroke: 4px var(--ink); paint-order: stroke fill; }
  .locked .line { font-family: var(--display); font-size: 1.5rem; }
  .locked .sub { font-size: 0.95rem; }

  /* ---- the story: you read a manga page on a dark desk ---- */
  .story { position: fixed; inset: 0; z-index: 70; display: grid; place-items: center; background: oklch(0.1 0.01 var(--hue, 195) / 0.96); outline: none; cursor: pointer; animation: fade 0.2s; }
  .bars { position: absolute; top: 14px; left: 50%; transform: translateX(-50%); width: min(92vw, 44rem); display: flex; gap: 5px; z-index: 3; }
  .bars span { flex: 1; height: 5px; background: oklch(1 0 0 / 0.22); overflow: hidden; }
  .bars span.done i { width: 100%; }
  .bars i { display: block; height: 100%; width: 0; background: var(--spot); }
  .bars i.run { animation: fill linear forwards; }
  .x { position: absolute; top: 24px; right: 18px; z-index: 3; width: 40px; height: 40px; display: grid; place-items: center; background: var(--paper); color: var(--ink); border: 3px solid var(--ink); cursor: pointer; }
  .folio { position: absolute; bottom: 14px; right: 22px; font-family: var(--display); letter-spacing: 0.1em; color: oklch(1 0 0 / 0.55); z-index: 3; }

  .sheet { container-type: size; position: relative; height: min(90vh, 62rem); aspect-ratio: 4 / 5; max-width: 94vw; background: var(--paper); color: var(--ink); border: 0.9cqmin solid var(--ink); box-shadow: 0 0 0 0.5vmin var(--paper), 1.6vmin 1.6vmin 0 var(--spot); padding: 4cqw; display: grid; gap: 3cqw; align-content: stretch; animation: page 0.4s var(--ease, ease-out); cursor: default; }
  .sheet.t1 { --spot: oklch(0.84 0.15 calc(var(--hue, 195) + 150)); --spot2: oklch(0.82 0.15 var(--hue, 195)); }
  .sheet.t2 { --spot: oklch(0.84 0.15 calc(var(--hue, 195) + 60)); --spot2: oklch(0.8 0.16 calc(var(--hue, 195) + 210)); }
  .sheet { grid-template-rows: 1fr auto; }
  .sheet > :first-child:last-child { grid-row: 1 / -1; }

  .pn { position: relative; border: 0.8cqw solid var(--ink); background: var(--paper); overflow: hidden; animation: slam 0.5s var(--ease, ease-out) backwards; animation-delay: var(--d, 0ms); min-height: 0; }
  .pn.full { grid-row: 1; }
  .pn.tone { background: var(--spot); }
  .dots { position: absolute; inset: 0; background: radial-gradient(circle, var(--ink) 1.3px, transparent 1.9px) 0 0 / 9px 9px; -webkit-mask-image: linear-gradient(115deg, #000, transparent 62%); mask-image: linear-gradient(115deg, #000, transparent 62%); opacity: 0.55; }
  .burst .rays { opacity: 1; }
  .plate { position: absolute; inset: 0; display: grid; place-content: center; text-align: center; gap: 1cqw; z-index: 1; }
  .plate::before { content: ''; position: absolute; inset: 12% 8%; background: var(--paper); border: 0.8cqw solid var(--ink); border-radius: 50%; transform: rotate(-3deg); z-index: -1; }
  .plate small { font-family: var(--display); font-size: 4.2cqw; letter-spacing: 0.14em; text-transform: uppercase; }
  .yr-big { display: block; font-family: var(--display); font-weight: 400; font-size: 24cqw; line-height: 0.9; color: var(--spot); -webkit-text-stroke: 1.3cqw var(--ink); paint-order: stroke fill; text-shadow: 1.2cqw 1.2cqw 0 var(--ink); }
  .in { display: block; font-family: var(--display); font-weight: 400; font-size: 6.4cqw; text-transform: uppercase; letter-spacing: 0.04em; }
  .plate h2 { margin: 0; }
  .num { font-family: var(--display); font-size: 26cqw; line-height: 0.9; color: var(--spot); -webkit-text-stroke: 1.4cqw var(--ink); paint-order: stroke fill; text-shadow: 1.3cqw 1.3cqw 0 var(--ink); }
  .num.mid { font-size: 13cqw; }
  .cap-line { font-family: var(--display); font-size: 6.6cqw; text-transform: uppercase; letter-spacing: 0.05em; }
  .seal { position: absolute; right: 4cqw; bottom: 4cqw; width: 11cqw; border: 0.7cqw solid var(--ink); z-index: 2; border-radius: 1.6cqw; }
  .pn .sfx { position: absolute; right: 3cqw; top: 3cqw; font-family: var(--display); font-size: 10cqw; color: var(--spot2); -webkit-text-stroke: 0.9cqw var(--ink); paint-order: stroke fill; transform: rotate(10deg); z-index: 2; animation: thud 0.45s 0.35s var(--ease, ease-out) backwards; }
  .pn .sfx.small { font-size: 7cqw; top: 1.5cqw; }
  .cap-box { justify-self: start; align-self: end; background: var(--paper); border: 0.7cqw solid var(--ink); padding: 1.6cqw 3cqw; font-family: var(--display); font-size: 5cqw; letter-spacing: 0.03em; animation: slam 0.45s var(--ease, ease-out) backwards; animation-delay: var(--d, 0ms); }
  .cap-box.top { align-self: start; background: var(--spot); }
  .sheet:has(.cap-box.top) { grid-template-rows: auto 1fr; }
  .sheet:has(.cap-box.top):has(.pn.wide) { grid-template-rows: auto minmax(0, 1fr) auto; }
  .giant { margin: 0; position: absolute; inset: 0; display: grid; place-content: center; text-align: center; padding: 0 4cqw; font-family: var(--display); font-weight: 400; font-size: 11.5cqw; line-height: 0.95; text-transform: uppercase; color: var(--paper); -webkit-text-stroke: 1.1cqw var(--ink); paint-order: stroke fill; text-shadow: 1cqw 1cqw 0 var(--ink); overflow-wrap: anywhere; z-index: 1; }
  .end .giant { font-size: 13cqw; color: var(--spot); }

  /* top show */
  .sheet:has(.poster) { grid-template-rows: minmax(0, 1fr) auto; grid-template-columns: 1fr; }
  .tall { display: grid; place-items: center; }
  .poster { position: relative; z-index: 1; height: 82%; aspect-ratio: 2 / 3; object-fit: cover; border: 0.9cqw solid var(--ink); box-shadow: 1.4cqw 1.4cqw 0 var(--ink); transform: rotate(-3deg); }
  .tag { position: absolute; left: 3cqw; top: 3cqw; z-index: 2; font-family: var(--display); font-size: 7cqw; background: var(--paper); border: 0.7cqw solid var(--ink); padding: 0.4cqw 2.4cqw; transform: rotate(-4deg); }
  .bubble-panel { display: grid; gap: 2cqw; padding: 3cqw; align-content: start; }
  .bubble { position: relative; background: #fff; border: 0.7cqw solid var(--ink); border-radius: 4cqw; padding: 2.6cqw 3.6cqw; font-size: 5.6cqw; line-height: 1.15; }
  .bubble::after { content: ''; position: absolute; left: 12%; top: 100%; width: 4cqw; height: 4cqw; background: #fff; border-right: 0.7cqw solid var(--ink); border-bottom: 0.7cqw solid var(--ink); transform: translateY(-2cqw) rotate(45deg) skew(10deg, 10deg); }
  .meta { font-size: 3.6cqw; margin-top: 1cqw; font-weight: 600; }

  /* top five */
  .strips { list-style: none; margin: 0; padding: 0; display: grid; gap: 2.4cqw; align-content: stretch; grid-auto-rows: 1fr; min-height: 0; }
  .strips li { display: grid; grid-template-columns: 11cqw 1fr auto; align-items: center; gap: 3cqw; border: 0.7cqw solid var(--ink); background: var(--paper); padding: 0 3cqw 0 0; transform: skewX(-5deg); animation: slam 0.45s var(--ease, ease-out) backwards; animation-delay: var(--d); min-height: 0; }
  .strips b { align-self: stretch; display: grid; place-items: center; background: var(--ink); color: var(--paper); font-family: var(--display); font-weight: 400; font-size: 7cqw; }
  .strips li.first b { background: var(--spot); color: var(--ink); }
  .strips span { font-weight: 800; font-size: 4.4cqw; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .strips em { font-style: normal; font-family: var(--display); font-size: 5cqw; }
  .sheet:has(.strips) { grid-template-rows: auto 1fr; }

  /* meters */
  .meters { list-style: none; margin: 0; padding: 0; display: grid; gap: 2cqw; }
  .meters li { display: grid; grid-template-columns: 28cqw 1fr 10cqw; gap: 2.4cqw; align-items: center; font-size: 4cqw; font-weight: 800; animation: slam 0.45s var(--ease, ease-out) backwards; animation-delay: var(--d); }
  .meters div { height: 5cqw; border: 0.6cqw solid var(--ink); background: var(--paper); }
  .meters i { display: block; height: 100%; background: var(--ink); background-image: radial-gradient(circle, var(--paper) 0.5cqw, transparent 0.8cqw); background-size: 2cqw 2cqw; transform-origin: left; animation: grow 0.7s 0.4s var(--ease, ease-out) backwards; }
  .meters em { font-style: normal; font-family: var(--display); text-align: right; font-size: 4.4cqw; }

  /* months */
  .chart { display: flex; align-items: end; gap: 1.4cqw; padding: 3cqw; }
  .col { flex: 1; display: grid; grid-template-rows: 1fr auto; height: 100%; justify-items: center; gap: 1cqw; }
  .col i { align-self: end; width: 100%; background: var(--paper); border: 0.6cqw solid var(--ink); background-image: repeating-linear-gradient(135deg, var(--ink) 0 0.45cqw, transparent 0.45cqw 1.4cqw); transform-origin: bottom; animation: growy 0.6s 0.45s var(--ease, ease-out) backwards; }
  .col.peak i { background: var(--spot); }
  .col span { font-family: var(--display); font-size: 3.4cqw; }
  .sheet:has(.chart):has(.pn.wide):has(.cap-box.top) { grid-template-rows: auto auto minmax(0, 1fr); }
  .pn.short { min-height: 26cqw; }

  /* character profile */
  .stats { list-style: none; margin: 0; padding: 0; display: grid; grid-template-columns: repeat(auto-fit, minmax(20cqw, 1fr)); gap: 2cqw; animation: slam 0.45s var(--ease, ease-out) backwards; animation-delay: var(--d); }
  .stats li { border: 0.7cqw solid var(--ink); padding: 1.4cqw 2.2cqw; display: grid; background: var(--paper); }
  .stats span { font-size: 2.8cqw; text-transform: uppercase; letter-spacing: 0.1em; font-weight: 800; }
  .stats b { font-family: var(--display); font-weight: 400; font-size: 6cqw; }
  .sheet:has(.stats) { grid-template-rows: auto minmax(0, 1.1fr) minmax(0, 1fr) auto; }

  .sheet .acts { justify-content: center; align-self: end; animation: slam 0.45s var(--ease, ease-out) backwards; animation-delay: var(--d); }
  .sheet .btn { background: var(--paper); color: var(--ink); border: 0.7cqw solid var(--ink); border-radius: 0; font-weight: 800; text-transform: uppercase; box-shadow: 0.9cqw 0.9cqw 0 var(--ink); font-size: 3.4cqw; padding: 1.4cqw 3cqw; height: auto; }
  .sheet .btn.go { background: var(--spot); }

  @keyframes fill { to { width: 100%; } }
  @keyframes grow { from { transform: scaleX(0); } }
  @keyframes growy { from { transform: scaleY(0); } }
  @keyframes page { from { opacity: 0; transform: translateX(4vw) rotate(1deg); } }
  @keyframes slam { 0% { opacity: 0; transform: scale(1.18); } 60% { opacity: 1; transform: scale(0.98); } 100% { transform: scale(1); } }
  @keyframes thud { 0% { opacity: 0; transform: rotate(10deg) scale(2.2); } 100% { opacity: 1; transform: rotate(10deg) scale(1); } }
  @media (prefers-reduced-motion: reduce) { .story *, .story { animation: none !important; } .bars i.run { width: 100%; } }
</style>
