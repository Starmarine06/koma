<script lang="ts">
  import * as api from './api'
  import Icon from './Icon.svelte'
  import { session } from './session.svelte'
  import { activity } from './activity.svelte'
  import { buildRecap, yearsWith, monthName, slideList, type RawEntry, type Recap } from './recap'
  import { preload, renderSummary, renderStories } from './recapcanvas'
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

  const slides = $derived(slideList(r))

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

  // ---- exports: the share card and the phone story pages are drawn on canvases (see recapcanvas.ts) ----
  const hueNow = () => Number(getComputedStyle(document.documentElement).getPropertyValue('--hue')) || 195
  let exporting = $state(false)
  const toBlob = (c: HTMLCanvasElement) => new Promise<Blob>((res, rej) => c.toBlob((b) => (b ? res(b) : rej(new Error('Couldn’t draw the card'))), 'image/png'))
  const bytesOf = async (c: HTMLCanvasElement) => Array.from(new Uint8Array(await (await toBlob(c)).arrayBuffer()))
  async function summary() { return renderSummary(r, await preload(r), hueNow()) }
  /** Puts the card on the clipboard. The picture is handed over as a promise so the click still counts while it is drawn. */
  const copyImage = () => navigator.clipboard.write([new ClipboardItem({ 'image/png': summary().then(toBlob) })])
  async function copyCard() {
    exporting = true
    try { await copyImage(); toast('Recap card copied. Paste it anywhere.', 'ok', 3000) }
    catch (e) { toast('Couldn’t copy: ' + errText(e), 'error') } finally { exporting = false }
  }

  // ---- share: open the app when it is installed, otherwise the website ----
  let shares = $state<api.ShareTarget[]>([])
  onMount(() => { api.shareTargets().then((t) => (shares = t)).catch(() => {}) })
  const shareText = $derived(`My ${r.year} anime recap: ${fmt(Math.round(r.hours))} hours${r.genres[0] ? `, mostly ${r.genres[0].name}` : ''}. #KomaRecap`)
  async function shareTo(t: api.ShareTarget) {
    exporting = true
    try {
      // apps can't take a picture through a link, so the card goes on the clipboard and you paste it in
      await copyImage()
      const via = await api.shareOpen(t.id, shareText)
      toast(`Card copied. ${t.name} ${via === 'app' ? 'app' : 'website'} opened: paste it in.`, 'ok', 6000)
    } catch (e) { toast(`Couldn’t share to ${t.name}: ` + errText(e), 'error') } finally { exporting = false }
  }
  async function saveCard() {
    exporting = true
    try {
      const path = await api.savePng(`koma-recap-${r.year}.png`, await bytesOf(await summary()))
      toast('Saved to ' + path, 'ok', 5000)
    } catch (e) { toast('Couldn’t save: ' + errText(e), 'error') } finally { exporting = false }
  }
  /** One 1080x1920 picture per slide plus the summary card, in a folder in Pictures\Koma, for stories and phone screens. */
  async function saveStories() {
    exporting = true
    try {
      toast('Drawing your story pages…', 'info', 2500)
      const art = await preload(r)
      const pages = renderStories(r, art, hueNow())
      const folder = `Recap ${r.year}`
      for (const pg of pages) await api.savePng(pg.name, await bytesOf(pg.canvas), folder)
      await api.savePng(`${String(pages.length + 1).padStart(2, '0')}-summary.png`, await bytesOf(renderSummary(r, art, hueNow())), folder)
      await api.openPictures(folder).catch(() => {})
      toast(`Saved ${pages.length + 1} pages to Pictures\Koma\${folder}. Send them to your phone.`, 'ok', 7000)
    } catch (e) { toast('Couldn’t save the pages: ' + errText(e), 'error') } finally { exporting = false }
  }
  const sfx = ['DON!', 'ZUUN!', 'BAAN!', 'DOKI!', 'GOGOGO', 'KYAA!']
  /** Big names shrink as they get longer so they stay inside their panel. */
  const big = (t: string) => `font-size: ${t.length <= 7 ? 19 : t.length <= 10 ? 15 : t.length <= 15 ? 11 : 8.5}cqw`
  const auraBg = (a: { hue: number }[]) => a.map((x, i) => `radial-gradient(circle at ${[22, 78, 50][i % 3]}% ${[28, 34, 78][i % 3]}%, oklch(0.74 0.2 ${x.hue}) 0, transparent 58%)`).join(', ')
</script>

{#snippet shareRow()}
  {#if shares.length}
    <div class="share" role="group" aria-label="Share your recap">
      <span class="lab">Share</span>
      {#each shares as t}
        <button class="chip-s" onclick={() => shareTo(t)} disabled={exporting} title={t.app ? `Opens the ${t.name} app` : `Opens ${t.name} in your browser`}>{t.name}<i class:app={t.app}>{t.app ? 'app' : 'web'}</i></button>
      {/each}
    </div>
  {/if}
{/snippet}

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
        <button class="btn" onclick={saveStories} disabled={exporting}>{exporting ? 'Drawing…' : 'Save for phone'}</button>
        <button class="btn" onclick={copyCard} disabled={exporting}>Copy share card</button>
        <button class="btn ghost" onclick={saveCard} disabled={exporting}>Save card</button>
      </div>
      {@render shareRow()}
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
          <ol class="strips">{#each r.topShows as t, i}<li style:--d="{120 + i * 110}ms" class:first={i === 0}><div class="th">{#if t.cover}<img src={api.img(t.cover)} alt="" />{/if}<b>{i + 1}</b></div><span>{t.title}</span><em>{fmt(Math.round(t.minutes / 60))}h</em></li>{/each}</ol>
        {:else if s.id === 'fun'}
          <div class="pn full burst" style="--d:0ms">
            <div class="rays" aria-hidden="true"></div>
            <div class="plate center"><span class="num">{fmt(r.films)}</span><span class="cap-line">feature films, back to back</span></div>
            <b class="sfx">{pop}</b>
          </div>
          <div class="cap-box" style="--d:350ms">Roughly 110 minutes each.</div>
        {:else if s.id === 'genres'}
          <div class="cap-box top" style="--d:0ms">What you reach for</div>
          <div class="pn wide tone" style="--d:150ms"><div class="dots" aria-hidden="true"></div><h2 class="giant" style={big(r.genres[0].name)}>{r.genres[0].name}</h2></div>
          <ul class="meters">{#each r.genres as g, i}<li style:--d="{300 + i * 100}ms"><span>{g.name}</span><div><i style:width="{Math.max(6, g.share * 100 / r.genres[0].share)}%"></i></div><em>{Math.round(g.share * 100)}%</em></li>{/each}</ul>
        {:else if s.id === 'aura'}
          <div class="cap-box top" style="--d:0ms">Your {r.year} aura</div>
          <div class="pn aura" style="--d:150ms"><div class="glow" style:background={auraBg(r.aura)}></div><div class="dots" aria-hidden="true"></div>
            <div class="chips">{#each r.aura as a}<span>{a.genre}</span>{/each}</div></div>
          <div class="cap-box" style="--d:350ms">Made from your top genres.</div>
        {:else if s.id === 'months'}
          <div class="cap-box top" style="--d:0ms">Your busiest month</div>
          <div class="pn wide short" style="--d:150ms"><h2 class="giant" style={big(monthName(r.busiestMonth!))}>{monthName(r.busiestMonth!)}</h2></div>
          <div class="pn chart" style="--d:300ms" aria-hidden="true">{#each r.months as m, i}<div class="col" class:peak={i === r.busiestMonth}><i style:height="{Math.max(4, (m / maxMonth) * 100)}%"></i><span>{monthName(i).slice(0, 1)}</span></div>{/each}</div>
        {:else if s.id === 'clock'}
          <div class="cap-box top" style="--d:0ms">When you watch</div>
          <div class="pn wide short" style="--d:150ms"><h2 class="giant" style={big(r.clock!.label)}>{r.clock!.label}</h2></div>
          <div class="pn chart" style="--d:300ms" aria-hidden="true">{#each r.clock!.hours as m, i}<div class="col thin" class:peak={i === r.clock!.hour}><i style:height="{Math.max(4, (m / Math.max(1, ...r.clock!.hours)) * 100)}%"></i><span>{i % 6 === 0 ? i : ''}</span></div>{/each}</div>
          <div class="cap-box" style="--d:450ms">{r.clock!.name}.</div>
        {:else if s.id === 'streak'}
          <div class="pn full burst" style="--d:0ms">
            <div class="rays" aria-hidden="true"></div>
            <div class="plate center"><span class="num">{r.streak}</span><span class="cap-line">days in a row</span></div>
            <b class="sfx">{pop}</b>
          </div>
          <div class="cap-box" style="--d:350ms">Your longest streak this year.</div>
        {:else if s.id === 'first'}
          <div class="pn tall tone" style="--d:0ms">
            <div class="dots" aria-hidden="true"></div>
            {#if r.firstShow!.item.cover}<img class="poster" src={api.img(r.firstShow!.item.cover)} alt="" />{/if}
            <div class="tag">First up</div>
          </div>
          <div class="pn bubble-panel" style="--d:300ms">
            <div class="bubble"><b>{r.firstShow!.item.title}</b></div>
            <p class="meta">Where your year began: {r.firstShow!.date}.</p>
          </div>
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
          {#if r.topManga[0]?.cover}
            <div class="pn tall tone" style="--d:0ms">
              <div class="dots" aria-hidden="true"></div>
              <img class="poster" src={api.img(r.topManga[0].cover)} alt="" />
              <div class="tag">{fmt(r.chapters)} ch</div>
            </div>
            <div class="pn bubble-panel" style="--d:300ms">
              <div class="bubble"><b>{r.topManga[0].title}</b></div>
              <p class="meta">{fmt(r.chapters)} chapters read this year.</p>
            </div>
          {:else}
            <div class="pn full burst" style="--d:0ms">
              <div class="rays" aria-hidden="true"></div>
              <div class="plate center"><span class="num">{fmt(r.chapters)}</span><span class="cap-line">chapters read</span></div>
            </div>
            {#if r.topManga[0]}<div class="cap-box" style="--d:350ms">Most read: {r.topManga[0].title}</div>{/if}
          {/if}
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
            <button class="btn go" onclick={saveStories} disabled={exporting}>{exporting ? 'Drawing…' : 'Save for phone'}</button>
            <button class="btn" onclick={copyCard} disabled={exporting}>Copy card</button>
            <button class="btn" onclick={saveCard} disabled={exporting}>Save card</button>
            <button class="btn ghost" onclick={() => (slide = 0)}><Icon name="replay" size={16} /> Read again</button>
          </div>
          <div class="share-wrap" style="--d:500ms">{@render shareRow()}</div>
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
  .share { display: flex; flex-wrap: wrap; gap: 0.5rem; align-items: center; }
  .share .lab { font-family: var(--display); text-transform: uppercase; letter-spacing: 0.06em; margin-right: 0.2rem; }
  .chip-s { display: inline-flex; align-items: center; gap: 0.45rem; background: var(--paper); color: var(--ink); border: 3px solid var(--ink); padding: 0.3rem 0.65rem; font: 800 0.85rem/1 system-ui, sans-serif; text-transform: uppercase; letter-spacing: 0.03em; cursor: pointer; box-shadow: 3px 3px 0 var(--ink); transform: skewX(-4deg); }
  .chip-s i { font-style: normal; font-size: 0.62rem; padding: 0.12rem 0.3rem; background: var(--ink); color: var(--paper); letter-spacing: 0.08em; }
  .chip-s i.app { background: var(--spot); color: var(--ink); }
  .chip-s:hover:not(:disabled) { transform: skewX(-4deg) translate(-2px, -2px); box-shadow: 5px 5px 0 var(--ink); }
  .chip-s:active:not(:disabled) { transform: skewX(-4deg) translate(2px, 2px); box-shadow: 1px 1px 0 var(--ink); }
  .chip-s:disabled { opacity: 0.55; cursor: progress; }
  .chip-s:focus-visible { outline: 3px solid var(--ink); outline-offset: 3px; }
  .share-wrap { animation: slam 0.45s var(--ease, ease-out) backwards; animation-delay: var(--d); justify-self: center; }
  .sheet .share { justify-content: center; }
  .sheet .share .lab { font-size: 3.6cqw; }
  .sheet .chip-s { font-size: 3cqw; border-width: 0.6cqw; box-shadow: 0.7cqw 0.7cqw 0 var(--ink); }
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
  .strips .th { position: relative; align-self: stretch; background: var(--ink); overflow: hidden; border-right: 0.7cqw solid var(--ink); }
  .strips .th img { position: absolute; inset: 0; width: 100%; height: 100%; object-fit: cover; transform: skewX(5deg) scale(1.15); }
  .strips .th b { position: absolute; left: 0; top: 0; background: var(--ink); color: var(--paper); font-size: 3.6cqw; padding: 0 1.2cqw; }
  .strips li.first .th b { background: var(--spot); color: var(--ink); }
  .strips b { align-self: stretch; display: grid; place-items: center; background: var(--ink); color: var(--paper); font-family: var(--display); font-weight: 400; font-size: 7cqw; }
  .strips li.first b { background: var(--spot); color: var(--ink); }
  .strips span { font-weight: 800; font-size: 4.4cqw; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .strips em { font-style: normal; font-family: var(--display); font-size: 5cqw; }
  .sheet:has(.strips) { grid-template-rows: auto 1fr; }

  /* aura */
  .aura { display: grid; place-items: end start; background: #10181a; }
  .aura .glow { position: absolute; inset: -10%; filter: blur(7cqw); opacity: 0.95; animation: breathe 6s ease-in-out infinite alternate; }
  .aura .dots { opacity: 0.35; -webkit-mask-image: linear-gradient(0deg, #000, transparent 70%); mask-image: linear-gradient(0deg, #000, transparent 70%); }
  .aura .chips { position: relative; display: grid; gap: 1.6cqw; padding: 4cqw; justify-items: start; }
  .aura .chips span { background: var(--paper); border: 0.7cqw solid var(--ink); padding: 1cqw 3cqw; font-family: var(--display); font-size: 6cqw; text-transform: uppercase; }
  .sheet:has(.aura) { grid-template-rows: auto minmax(0, 1fr) auto; }
  .col.thin { gap: 0.4cqw; }
  .chart:has(.thin) { gap: 0.5cqw; }
  .chart .thin span { font-size: 2.6cqw; }
  @keyframes breathe { to { transform: scale(1.12) rotate(4deg); } }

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
