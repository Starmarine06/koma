<script lang="ts">
  import * as api from './api'
  import Icon from './Icon.svelte'
  import ShowTile from './ShowTile.svelte'
  import { openMedia } from './nav.svelte'
  import { watch, watching, toggleWatch, setMode, refreshWatch } from './watch.svelte'
  import { toast } from './toast.svelte'
  import { ago, countdown, currentSeason, dayKey, dayLabel, errText, timeOfDay } from './util'
  import { isHidden } from './hidden.svelte'
  import { near } from './near'

  const SEASONS = ['WINTER', 'SPRING', 'SUMMER', 'FALL'] as const
  const GENRES = ['Action', 'Adventure', 'Comedy', 'Drama', 'Ecchi', 'Fantasy', 'Horror', 'Mahou Shoujo', 'Mecha', 'Music', 'Mystery', 'Psychological', 'Romance', 'Sci-Fi', 'Slice of Life', 'Sports', 'Supernatural', 'Thriller']
  const FORMATS: [string, string][] = [['', 'Any format'], ['TV', 'TV'], ['MOVIE', 'Movies'], ['ONA', 'ONA'], ['OVA', 'OVA'], ['SPECIAL', 'Specials'], ['TV_SHORT', 'Shorts']]
  const SORTS: [string, string][] = [['POPULARITY_DESC', 'Most popular'], ['TRENDING_DESC', 'Trending'], ['SCORE_DESC', 'Highest rated'], ['START_DATE_DESC', 'Newest first'], ['START_DATE', 'Oldest first'], ['TITLE_ROMAJI', 'A to Z']]
  const STATUSES: [string, string][] = [['', 'Any status'], ['RELEASING', 'Airing now'], ['NOT_YET_RELEASED', 'Not yet out'], ['FINISHED', 'Finished']]
  const cap = (s: string) => s[0] + s.slice(1).toLowerCase()

  // module-level so coming back from a title keeps the place
  const cur = currentSeason()
  const st = $state({
    tab: 'season' as 'season' | 'new' | 'schedule' | 'watching',
    season: cur.season as string, year: cur.year, format: '', genre: '', sort: 'POPULARITY_DESC', status: '', q: '',
    mine: false, day: 0,
  })

  let cards = $state<api.Card[]>([])
  // the season grid draws 60 at a time and asks for more as you scroll
  let limit = $state(60)
  let page = $state(1)
  let hasNext = $state(false)
  let loading = $state(false)
  let error = $state('')
  let gen = 0
  let now = $state(Date.now() / 1000)
  $effect(() => { const t = setInterval(() => (now = Date.now() / 1000), 30000); return () => clearInterval(t) })

  const days = $derived.by(() => {
    const out: { from: number; to: number; label: string }[] = []
    const base = new Date(); base.setHours(0, 0, 0, 0)
    for (let i = 0; i < 7; i++) {
      const d = new Date(base); d.setDate(d.getDate() + i)
      const e = new Date(d); e.setDate(e.getDate() + 1)
      const from = d.getTime() / 1000
      out.push({ from: i === 0 ? Math.max(from, now) : from, to: e.getTime() / 1000, label: i === 0 ? 'Today' : i === 1 ? 'Tomorrow' : d.toLocaleDateString(undefined, { weekday: 'short', day: 'numeric' }) })
    }
    return out
  })

  async function load(reset: boolean) {
    if (st.tab === 'watching') return
    const my = ++gen
    if (reset) { cards = []; page = 1; hasNext = false; limit = 60 }
    loading = true
    error = ''
    const p = reset ? 1 : page + 1
    try {
      let r: api.CardPage
      if (st.tab === 'season') {
        r = await api.browseSeason({ season: st.season, year: st.year, sort: st.sort, format: st.format || undefined, genre: st.genre || undefined, status: st.status || undefined, search: st.q.trim() || undefined, page: p })
      } else if (st.tab === 'new') {
        r = await api.browseRecent(p)
      } else {
        const d = days[st.day]
        r = await api.browseSchedule(Math.floor(d.from), Math.floor(d.to), p)
      }
      if (my !== gen) return
      cards = reset ? r.cards : [...cards, ...r.cards]
      page = p
      hasNext = r.has_next && r.cards.length > 0
    } catch (e) {
      if (my === gen) error = errText(e)
    } finally {
      if (my === gen) loading = false
    }
  }

  $effect(() => {
    st.tab; st.season; st.year; st.format; st.genre; st.sort; st.status; st.day
    const q = st.q
    const t = setTimeout(() => load(true), st.tab === 'season' && q.trim() ? 350 : 0)
    return () => clearTimeout(t)
  })
  $effect(() => { if (st.tab === 'watching') { refreshWatch(); api.notesSeen().then(refreshWatch).catch(() => {}) } })

  function step(by: number) {
    let i = SEASONS.indexOf(st.season as (typeof SEASONS)[number]) + by
    let y = st.year
    if (i < 0) { i = 3; y-- } else if (i > 3) { i = 0; y++ }
    st.season = SEASONS[i]; st.year = y
  }
  const jump = (by: number) => { const c = currentSeason(); st.season = c.season; st.year = c.year; for (let i = 0; i < Math.abs(by); i++) step(Math.sign(by)) }
  const years = $derived(Array.from({ length: new Date().getFullYear() + 2 - 1989 }, (_, i) => new Date().getFullYear() + 1 - i))
  const isNow = $derived(st.season === cur.season && st.year === cur.year)

  const shown = $derived((st.mine ? cards.filter((c) => watching(c.media.id, c.media.kind)) : cards).filter((c) => !isHidden(c.media.kind, c.media.id)))
  function more() {
    if (loading || st.tab !== 'season') return
    if (shown.length > limit) limit += 60
    else if (hasNext) load(false)
  }
  const feed = $derived.by(() => {
    const groups: { key: number; label: string; items: api.Card[] }[] = []
    for (const c of shown) {
      const at = (st.tab === 'new' ? c.aired_at : c.aired_at) ?? 0
      const k = dayKey(at)
      let g = groups.find((x) => x.key === k)
      if (!g) { g = { key: k, label: dayLabel(at, now), items: [] }; groups.push(g) }
      g.items.push(c)
    }
    return groups
  })

  const tog = (c: api.Card) => toggleWatch({ id: c.media.id, kind: c.media.kind, title: c.media.title, cover: c.media.cover_url })
  const open = (c: api.Card) => openMedia(c.media.id, c.media.kind)

  async function checkNow() {
    try {
      const n = await api.watchCheckNow()
      await refreshWatch()
      toast(n ? `${n} update${n > 1 ? 's' : ''} found` : 'Nothing new yet', n ? 'ok' : 'info')
    } catch (e) { toast(errText(e), 'error') }
  }

  let notify = $state(true)
  $effect(() => { api.settingGet('notify').then((v) => (notify = v !== '0')).catch(() => {}) })
  const setNotify = (v: boolean) => { notify = v; api.settingSet('notify', v ? '1' : '0') }

  function stateLine(r: api.WatchRow): string {
    if (r.done) return r.status === 'CANCELLED' ? 'Cancelled' : 'Fully released'
    if (r.status === 'NOT_YET_RELEASED') return r.next_at ? `Starts ${countdown(r.next_at, now).replace('in ', 'in ')}` : 'Not yet released'
    if (r.next_at) return `Airing · ${r.last_episode} out · next ${countdown(r.next_at, now)}`
    return `Airing · ${r.last_episode} out`
  }
  const unseenCount = $derived(watch.notes.filter((n) => !n.seen).length)
</script>

<div class="page">
  <div class="page-head">
    <h1>Discover</h1>
    <div class="seg" role="group" aria-label="View">
      <button aria-pressed={st.tab === 'season'} class:on={st.tab === 'season'} onclick={() => (st.tab = 'season')}>Season</button>
      <button aria-pressed={st.tab === 'new'} class:on={st.tab === 'new'} onclick={() => (st.tab = 'new')}>New episodes</button>
      <button aria-pressed={st.tab === 'schedule'} class:on={st.tab === 'schedule'} onclick={() => (st.tab = 'schedule')}>Schedule</button>
      <button aria-pressed={st.tab === 'watching'} class:on={st.tab === 'watching'} onclick={() => (st.tab = 'watching')}>
        Watching for {#if watch.rows.length}<small>{watch.rows.length}</small>{/if}{#if unseenCount}<b class="dot" aria-hidden="true"></b><span class="sr">, {unseenCount} new</span>{/if}
      </button>
    </div>
  </div>

  {#if st.tab === 'season'}
    <div class="bar">
      <div class="seasons" role="group" aria-label="Season">
        <button class="btn icon ghost" onclick={() => step(-1)} aria-label="Previous season"><Icon name="back" size={16} /></button>
        {#each SEASONS as s}
          <button class="chip" class:on={st.season === s} aria-pressed={st.season === s} onclick={() => (st.season = s)}>{cap(s)}</button>
        {/each}
        <button class="btn icon ghost" onclick={() => step(1)} aria-label="Next season"><Icon name="forward" size={16} /></button>
        <select class="field year" bind:value={st.year} aria-label="Year">{#each years as y}<option value={y}>{y}</option>{/each}</select>
      </div>
      <div class="quick">
        <button class="chip" class:on={isNow} aria-pressed={isNow} onclick={() => jump(0)}>This season</button>
        <button class="chip" onclick={() => jump(1)}>Next season</button>
      </div>
    </div>
    <div class="bar filters">
      <input class="field q" placeholder="Search within {cap(st.season)} {st.year}" aria-label="Search within {cap(st.season)} {st.year}" bind:value={st.q} />
      <select class="field" bind:value={st.format} aria-label="Format">{#each FORMATS as [v, l]}<option value={v}>{l}</option>{/each}</select>
      <select class="field" bind:value={st.genre} aria-label="Genre"><option value="">Any genre</option>{#each GENRES as g}<option value={g}>{g}</option>{/each}</select>
      <select class="field" bind:value={st.status} aria-label="Status">{#each STATUSES as [v, l]}<option value={v}>{l}</option>{/each}</select>
      <select class="field" bind:value={st.sort} aria-label="Sort">{#each SORTS as [v, l]}<option value={v}>{l}</option>{/each}</select>
    </div>
  {:else if st.tab === 'new'}
    <div class="bar">
      <p class="dim lead">Episodes that aired most recently, as they land.</p>
      <label class="check"><input type="checkbox" bind:checked={st.mine} /> Only titles I’m watching for</label>
    </div>
  {:else if st.tab === 'schedule'}
    <div class="bar">
      <div class="seasons" role="group" aria-label="Day">
        {#each days as d, i}<button class="chip" class:on={st.day === i} aria-pressed={st.day === i} onclick={() => (st.day = i)}>{d.label}</button>{/each}
      </div>
      <label class="check"><input type="checkbox" bind:checked={st.mine} /> Only titles I’m watching for</label>
    </div>
  {/if}

  {#if st.tab === 'watching'}
    <section class="wrap">
      <div class="row-head">
        <p class="dim lead">Mark a title with <Icon name="bell" size={14} /> and Koma tells you when it’s fully released, or when each new episode lands.</p>
        <label class="check"><input type="checkbox" checked={notify} onchange={(e) => setNotify(e.currentTarget.checked)} /> Desktop notifications</label>
        <button class="btn" onclick={checkNow}><Icon name="refresh" size={15} /> Check now</button>
      </div>

      {#if watch.notes.length}
        <div class="notes panel">
          <div class="row-head tight"><h2 class="legend">Updates</h2><button class="btn ghost" onclick={() => api.notesClear().then(refreshWatch)}>Clear</button></div>
          {#each watch.notes.slice(0, 8) as n (n.id)}
            <button class="note" class:fresh={!n.seen} onclick={() => n.media_id && n.kind && openMedia(n.media_id, n.kind)}>
              <Icon name="bell" size={15} />
              <span class="t"><strong>{n.title}</strong><small class="dim">{n.body}</small></span>
              <small class="dim">{ago(n.at, now)}</small>
            </button>
          {/each}
        </div>
      {/if}

      {#if watch.rows.length === 0}
        <div class="empty panel">
          <h2>Nothing on your list yet</h2>
          <p>Browse a season, hover a poster and press the bell. Planning to watch something that’s still airing? Add it and we’ll let you know when the last episode is out.</p>
          <button class="btn primary" onclick={() => (st.tab = 'season')}>Browse this season</button>
        </div>
      {:else}
        <ul class="rows">
          {#each watch.rows as r (r.kind + r.media_id)}
            <li class="wrow panel" class:done={r.done}>
              <button class="who" onclick={() => openMedia(r.media_id, r.kind)}>
                {#if r.cover}<img src={api.img(r.cover)} alt="" loading="lazy" />{:else}<span class="ph"></span>{/if}
                <span class="t"><strong>{r.title}</strong><small class="dim">{stateLine(r)}</small></span>
              </button>
              <div class="seg small" role="group" aria-label="Notify me">
                <button class:on={r.mode === 'finished'} aria-pressed={r.mode === 'finished'} onclick={() => setMode(r, 'finished')} title="One note when every episode is out">When fully out</button>
                <button class:on={r.mode === 'episodes'} aria-pressed={r.mode === 'episodes'} onclick={() => setMode(r, 'episodes')} title="A note for each new episode">Every episode</button>
              </div>
              <button class="btn icon ghost" onclick={() => api.watchRemove(r.media_id, r.kind).then(refreshWatch)} aria-label="Remove {r.title}" title="Remove"><Icon name="close" size={16} /></button>
            </li>
          {/each}
        </ul>
      {/if}
    </section>
  {:else if error}
    <div class="empty panel">
      <Icon name="alert" size={22} />
      <h2>AniList didn’t answer</h2>
      <p class="err selectable">{error}</p>
      <button class="btn" onclick={() => load(true)}><Icon name="refresh" size={16} /> Try again</button>
    </div>
  {:else if loading && cards.length === 0}
    <div class="grid">{#each Array(12) as _}<div class="skeleton" style="aspect-ratio: 2/3.3"></div>{/each}</div>
  {:else if shown.length === 0}
    <div class="empty">
      <h2>{st.mine ? 'None of your titles here' : 'Nothing found'}</h2>
      <p>{st.mine ? 'Turn off the filter to see everything.' : st.tab === 'schedule' ? 'Nothing is scheduled for this day.' : 'Try a different season or fewer filters.'}</p>
    </div>
  {:else if st.tab === 'season'}
    <div class="grid" class:busy={loading}>
      {#each shown.slice(0, limit) as c (c.media.id)}
        <ShowTile card={c} watching={!!watching(c.media.id, c.media.kind)} ontoggle={() => tog(c)} onopen={() => open(c)} />
      {/each}
    </div>
    {#if shown.length > limit || hasNext}
      {#key `${limit}-${shown.length}`}<div class="sentinel" use:near={more}></div>{/key}
    {/if}
  {:else}
    {#each feed as g (g.key)}
      <section class="day">
        <h2 class="legend">{g.label}</h2>
        <ul class="rows">
          {#each g.items as c (c.media.id + ':' + c.aired_episode)}
            <li class="frow">
              <button class="who" onclick={() => open(c)}>
                {#if c.media.cover_url}<img src={api.img(c.media.cover_url)} alt="" loading="lazy" />{:else}<span class="ph"></span>{/if}
                <span class="t">
                  <strong>{c.media.title}</strong>
                  <small class="dim">Episode {c.aired_episode}{c.episodes ? ` of ${c.episodes}` : ''} · {c.format?.replaceAll('_', ' ') ?? ''}</small>
                </span>
              </button>
              <span class="when" class:soon={st.tab === 'schedule'}>
                {#if st.tab === 'new'}{ago(c.aired_at ?? 0, now)}{:else}<strong>{timeOfDay(c.aired_at ?? 0)}</strong><small class="dim">{countdown(c.aired_at ?? 0, now)}</small>{/if}
              </span>
              <button class="btn icon ghost bellb" class:on={!!watching(c.media.id, c.media.kind)} onclick={() => tog(c)} aria-pressed={!!watching(c.media.id, c.media.kind)}
                aria-label="Notify me about {c.media.title}" title="Notify me"><Icon name="bell" size={16} /></button>
            </li>
          {/each}
        </ul>
      </section>
    {/each}
  {/if}

  {#if hasNext && st.tab !== 'watching'}
    <div class="more"><button class="btn" onclick={() => load(false)} disabled={loading}>{loading ? 'Loading…' : 'Load more'}</button></div>
  {/if}
</div>

<style>
  .bar { display: flex; gap: var(--s3); margin-bottom: var(--s4); flex-wrap: wrap; align-items: center; justify-content: space-between; }
  .bar.filters { justify-content: flex-start; margin-bottom: var(--s5); }
  .seasons { display: flex; gap: var(--s2); align-items: center; flex-wrap: wrap; }
  .year { width: 6rem; margin-left: var(--s2); }
  .quick { display: flex; gap: var(--s2); }
  .q { flex: 1; min-width: 200px; }
  .lead { font-size: 0.88rem; display: inline-flex; gap: 6px; align-items: center; flex-wrap: wrap; }
  .check { display: inline-flex; align-items: center; gap: var(--s2); font-size: 0.86rem; color: var(--dim); cursor: pointer; }
  .check input { accent-color: var(--accent); cursor: pointer; }
  .dot { display: inline-block; width: 7px; height: 7px; border-radius: 99px; background: var(--accent); margin-left: 6px; vertical-align: middle; }
  small { font-size: 0.76rem; }
  .busy { opacity: 0.6; transition: opacity 0.15s; }
  .sentinel { height: 1px; }
  .more { display: flex; justify-content: center; padding: var(--s5); }
  .wrap { display: grid; gap: var(--s4); }
  .row-head { display: flex; gap: var(--s4); align-items: center; flex-wrap: wrap; justify-content: space-between; }
  .row-head.tight { margin-bottom: var(--s2); }
  .row-head h2 { font-size: 0.8rem; color: var(--dim); }
  .notes { padding: var(--s3); display: grid; gap: 2px; }
  .note { all: unset; box-sizing: border-box; display: flex; gap: var(--s3); align-items: center; padding: var(--s2) var(--s3); border-radius: var(--radius); cursor: pointer; color: var(--dim); }
  .note:hover { background: var(--panel-2); }
  .note:focus-visible { outline: 2px solid var(--accent); }
  .note.fresh { color: var(--text); }
  .note.fresh :global(svg) { color: var(--accent); }
  .note .t { display: grid; flex: 1; min-width: 0; }
  .rows { list-style: none; margin: 0; padding: 0; display: grid; gap: var(--s2); }
  .wrow, .frow { display: flex; align-items: center; gap: var(--s3); padding: var(--s2) var(--s3); }
  .frow { border-radius: var(--radius); }
  .frow:hover { background: var(--panel); }
  .wrow.done { opacity: 0.72; }
  .who { all: unset; box-sizing: border-box; flex: 1; min-width: 0; display: flex; gap: var(--s3); align-items: center; cursor: pointer; border-radius: var(--radius); }
  .who:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
  .who img, .ph { width: 40px; aspect-ratio: 2 / 3; object-fit: cover; border-radius: 5px; background: var(--panel-2); flex: none; }
  .t { display: grid; min-width: 0; }
  .t strong { font-weight: 600; font-size: 0.92rem; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .seg.small button { height: 1.6rem; font-size: 0.8rem; padding: 0 var(--s3); }
  .day { margin-bottom: var(--s5); }
  .day h2 { font-size: 0.78rem; color: var(--dim); margin-bottom: var(--s2); position: sticky; top: 0; background: var(--bg); padding: var(--s2) 0; z-index: 1; }
  .when { display: grid; text-align: right; font-size: 0.84rem; color: var(--dim); min-width: 5.5rem; }
  .when strong { color: var(--text); font-weight: 600; }
  .bellb.on { color: var(--accent); background: var(--accent-soft); }
</style>
