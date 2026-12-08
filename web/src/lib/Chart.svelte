<script lang="ts">
  import * as api from './api'
  import Icon from './Icon.svelte'
  import { openMedia } from './nav.svelte'
  import { showMenu } from './ctxmenu.svelte'
  import { session, entryFor } from './session.svelte'
  import { matches, loadMatches, matchTitle } from './match.svelte'
  import { countdown, currentSeason, dateText, errText, finishEstimate, timeOfDay } from './util'

  const SEASONS = ['WINTER', 'SPRING', 'SUMMER', 'FALL'] as const
  const FORMATS: [string, string][] = [['TV', 'TV'], ['', 'All formats'], ['ONA', 'ONA'], ['MOVIE', 'Movies']]
  const cap = (s: string) => s[0] + s.slice(1).toLowerCase()

  // module-level so coming back from a title keeps the place
  const cur = currentSeason()
  const st = $state({ season: cur.season as string, year: cur.year, format: 'TV', mine: false })

  let cards = $state<api.Card[]>([])
  let loading = $state(false)
  let error = $state('')
  let gen = 0
  let now = $state(Date.now() / 1000)
  $effect(() => { const t = setInterval(() => (now = Date.now() / 1000), 30000); return () => clearInterval(t) })

  async function load() {
    const my = ++gen
    cards = []
    loading = true
    error = ''
    try {
      const all: api.Card[] = []
      for (let p = 1; p <= 8; p++) {
        const r = await api.browseSeason({ season: st.season, year: st.year, sort: 'POPULARITY_DESC', format: st.format || undefined, page: p })
        if (my !== gen) return
        all.push(...r.cards)
        cards = [...all]
        if (!r.has_next || r.cards.length === 0) break
      }
      loadMatches(all.map((c) => c.media.id))
    } catch (e) {
      if (my === gen) error = errText(e)
    } finally {
      if (my === gen) loading = false
    }
  }
  $effect(() => { st.season; st.year; st.format; load() })
  $effect(() => { if (session.user) loadMatches(cards.map((c) => c.media.id)) })

  function step(by: number) {
    let i = SEASONS.indexOf(st.season as (typeof SEASONS)[number]) + by
    let y = st.year
    if (i < 0) { i = 3; y-- } else if (i > 3) { i = 0; y++ }
    st.season = SEASONS[i]; st.year = y
  }
  const isNow = $derived(st.season === cur.season && st.year === cur.year)

  const shown = $derived(st.mine ? cards.filter((c) => !!entryFor(c.media.id, c.media.kind)) : cards)

  // one column per weekday, starting with today; shows sit under the day their next episode airs, in time order
  const columns = $derived.by(() => {
    const today = new Date(now * 1000).getDay()
    const cols = Array.from({ length: 7 }, (_, i) => {
      const dow = (today + i) % 7
      const d = new Date(now * 1000); d.setDate(d.getDate() + i)
      return { dow, label: i === 0 ? 'Today' : i === 1 ? 'Tomorrow' : d.toLocaleDateString(undefined, { weekday: 'long' }), date: d.toLocaleDateString(undefined, { month: 'short', day: 'numeric' }), items: [] as api.Card[] }
    })
    for (const c of shown) {
      if (!c.next_airing) continue
      const dow = new Date(c.next_airing.at * 1000).getDay()
      cols.find((x) => x.dow === dow)?.items.push(c)
    }
    for (const col of cols) col.items.sort((a, b) => timeMin(a) - timeMin(b))
    return cols
  })
  const timeMin = (c: api.Card) => { const d = new Date(c.next_airing!.at * 1000); return d.getHours() * 60 + d.getMinutes() }
  const unscheduled = $derived(shown.filter((c) => !c.next_airing))
  const airingCount = $derived(shown.filter((c) => c.next_airing).length)
</script>

<div class="page">
  <header class="top">
    <div class="titles"><h1>Chart</h1><p class="dim">The week of {cap(st.season)} {st.year}, by day and time, with a countdown to each episode.</p></div>
    <div class="ctl">
      <div class="stepper">
        <button class="btn icon" onclick={() => step(-1)} aria-label="Previous season"><Icon name="back" size={16} /></button>
        <strong class="legend">{cap(st.season)} {st.year}</strong>
        <button class="btn icon" onclick={() => step(1)} aria-label="Next season"><Icon name="forward" size={16} /></button>
      </div>
      {#if !isNow}<button class="btn ghost" onclick={() => { st.season = cur.season; st.year = cur.year }}>This season</button>{/if}
      <select class="field" bind:value={st.format} aria-label="Format">{#each FORMATS as [v, l]}<option value={v}>{l}</option>{/each}</select>
      {#if session.user}<button class="btn" class:primary={st.mine} aria-pressed={st.mine} onclick={() => (st.mine = !st.mine)}>On my list</button>{/if}
    </div>
  </header>

  {#if error}
    <div class="empty panel"><h2>Couldn’t load the chart</h2><p class="err selectable">{error}</p><button class="btn" onclick={load}>Try again</button></div>
  {:else}
    {#if loading && cards.length === 0}
      <div class="grid">{#each Array(7) as _}<div class="col"><div class="skeleton" style="height: 2rem"></div><div class="skeleton" style="height: 9rem"></div><div class="skeleton" style="height: 9rem"></div></div>{/each}</div>
    {:else}
      <div class="grid">
        {#each columns as col, i}
          <section class="col" class:today={i === 0}>
            <h2><span>{col.label}</span><small class="dim">{col.date} · {col.items.length}</small></h2>
            {#each col.items as c (c.media.id)}
              {@const m = matches[c.media.id]}
              {@const e = entryFor(c.media.id, c.media.kind)}
              {@const fin = finishEstimate(c.next_airing, c.episodes)}
              <button class="show" onclick={() => openMedia(c.media.id, c.media.kind)} title={c.media.title}
                oncontextmenu={(ev) => showMenu(ev, [{ label: 'Open', run: () => openMedia(c.media.id, c.media.kind) }, 'sep', { label: 'Copy title', run: () => navigator.clipboard.writeText(c.media.title) }])}>
                {#if c.media.cover_url}<img src={api.img(c.media.cover_url)} alt="" loading="lazy" decoding="async" />{:else}<span class="ph"></span>{/if}
                <span class="info">
                  <span class="name">{c.media.title}</span>
                  <span class="when legend">{timeOfDay(c.next_airing!.at)} · Ep {c.next_airing!.episode} {countdown(c.next_airing!.at, now)}</span>
                  <span class="row dim">
                    {#if c.score}<span>{c.score}%</span>{/if}
                    {#if c.episodes}<span>{c.episodes} eps</span>{/if}
                    {#if fin}<span title="Estimated, weekly releases">ends ~{dateText(fin)}</span>{/if}
                  </span>
                  <span class="row">
                    {#if m?.matched}<span class="chip match" title={matchTitle(m)}>{m.matched}% match</span>{/if}
                    {#if e}<span class="chip list">{e.status.toLowerCase()}{e.progress ? ` · ${e.progress}` : ''}</span>{/if}
                  </span>
                </span>
              </button>
            {:else}
              <p class="none dim">Nothing airs.</p>
            {/each}
          </section>
        {/each}
      </div>

      {#if unscheduled.length}
        <section class="rest">
          <h2 class="legend">No weekly schedule ({unscheduled.length})</h2>
          <p class="dim">Finished, not scheduled yet, or released all at once.</p>
          <div class="chips">
            {#each unscheduled as c (c.media.id)}
              {@const m = matches[c.media.id]}
              <button class="mini" onclick={() => openMedia(c.media.id, c.media.kind)} title={c.media.title}>
                {#if c.media.cover_url}<img src={api.img(c.media.cover_url)} alt="" loading="lazy" decoding="async" />{/if}
                <span>{c.media.title}</span>
                {#if m?.matched}<b class="match-s">{m.matched}%</b>{/if}
              </button>
            {/each}
          </div>
        </section>
      {/if}
      {#if loading}<p class="dim pad">Loading more…</p>{:else if airingCount === 0 && unscheduled.length === 0}<p class="dim pad">Nothing found for this season and format.</p>{/if}
    {/if}
  {/if}
</div>

<style>
  .page { padding: var(--s5) var(--s6) var(--s7); display: grid; gap: var(--s4); }
  .top { display: flex; justify-content: space-between; align-items: end; flex-wrap: wrap; gap: var(--s4); }
  h1 { margin: 0; font-size: 1.8rem; letter-spacing: -0.02em; }
  .titles p { margin: 4px 0 0; }
  .ctl { display: flex; gap: var(--s3); align-items: center; flex-wrap: wrap; }
  .stepper { display: inline-flex; align-items: center; gap: var(--s2); }
  .stepper strong { min-width: 8.5rem; text-align: center; }
  .grid { display: grid; grid-template-columns: repeat(7, minmax(190px, 1fr)); gap: var(--s3); overflow-x: auto; padding-bottom: var(--s3); align-items: start; }
  .col { display: grid; gap: var(--s2); align-content: start; min-width: 0; }
  .col h2 { display: flex; justify-content: space-between; align-items: baseline; font-size: 0.95rem; margin: 0 0 var(--s1, 4px); padding: var(--s2) var(--s3); border-radius: var(--radius); background: var(--panel); position: sticky; top: 0; z-index: 2; }
  .col.today h2 { background: color-mix(in oklch, var(--accent) 24%, var(--panel)); }
  .show { all: unset; box-sizing: border-box; cursor: pointer; display: flex; gap: var(--s2); padding: var(--s2); border-radius: var(--radius); border: 1px solid var(--line); background: var(--panel); transition: border-color 0.18s, transform 0.2s var(--ease); }
  .show:hover, .show:focus-visible { border-color: var(--accent); transform: translateY(-2px); }
  .show:focus-visible { outline: 2px solid var(--accent); }
  .show img, .ph { width: 52px; aspect-ratio: 2/3; object-fit: cover; border-radius: calc(var(--radius) - 3px); flex: none; background: var(--panel-2); }
  .info { display: grid; gap: 3px; min-width: 0; align-content: start; }
  .name { font-size: 0.86rem; line-height: 1.25; font-weight: 600; display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; }
  .when { font-size: 0.74rem; color: var(--accent); }
  .row { display: flex; flex-wrap: wrap; gap: 3px 8px; font-size: 0.72rem; }
  .chip { font-size: 0.7rem; padding: 1px 7px; border-radius: 99px; border: 1px solid var(--line); }
  .chip.match { background: color-mix(in oklch, var(--accent) 22%, transparent); border-color: color-mix(in oklch, var(--accent) 55%, transparent); cursor: help; }
  .chip.list { color: var(--dim); }
  .none { margin: var(--s2); font-size: 0.82rem; }
  .rest { margin-top: var(--s4); }
  .rest h2 { font-size: 1rem; margin: 0; }
  .chips { display: flex; flex-wrap: wrap; gap: var(--s2); margin-top: var(--s3); }
  .mini { all: unset; box-sizing: border-box; cursor: pointer; display: inline-flex; align-items: center; gap: var(--s2); max-width: 22rem; padding: 4px var(--s3) 4px 4px; border-radius: 99px; border: 1px solid var(--line); background: var(--panel); font-size: 0.8rem; }
  .mini:hover, .mini:focus-visible { border-color: var(--accent); }
  .mini img { width: 28px; height: 28px; border-radius: 50%; object-fit: cover; }
  .mini span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .match-s { color: var(--accent); font-size: 0.74rem; }
  .pad { padding: var(--s3) 0; }
</style>
