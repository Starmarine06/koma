<script lang="ts">
  import * as api from './api'
  import Label from './Label.svelte'
  import Icon from './Icon.svelte'
  import { data } from './data.svelte'
  import { nav, openMedia, openSource, go } from './nav.svelte'
  import { errText } from './util'
  import { playCard } from './playback.svelte'
  import { entryFor } from './session.svelte'
  import { isHidden } from './hidden.svelte'
  import { near } from './near'

  // kept at module level so coming back from a detail page keeps your place
  const st = $state({ kind: 'anime' as api.Kind, src: 'anilist', q: '', mode: 'popular' as 'popular' | 'latest', genre: '', year: '', format: '', status: '', sort: '', hideListed: false })

  const GENRES = ['Action', 'Adventure', 'Comedy', 'Drama', 'Ecchi', 'Fantasy', 'Horror', 'Mahou Shoujo', 'Mecha', 'Music', 'Mystery', 'Psychological', 'Romance', 'Sci-Fi', 'Slice of Life', 'Sports', 'Supernatural', 'Thriller']
  const FORMATS = $derived(st.kind === 'anime' ? [['TV', 'TV'], ['MOVIE', 'Movie'], ['OVA', 'OVA'], ['ONA', 'ONA'], ['SPECIAL', 'Special']] : [['MANGA', 'Manga'], ['NOVEL', 'Novel'], ['ONE_SHOT', 'One shot']])
  const STATUSES = [['RELEASING', 'Airing'], ['FINISHED', 'Finished'], ['NOT_YET_RELEASED', 'Not yet out']]
  const SORTS = [['POPULARITY_DESC', 'Most popular'], ['SCORE_DESC', 'Top rated'], ['TRENDING_DESC', 'Trending'], ['START_DATE_DESC', 'Newest'], ['FAVOURITES_DESC', 'Most loved'], ['TITLE_ROMAJI', 'A to Z']]
  const thisYear = new Date().getFullYear()
  const YEARS = Array.from({ length: thisYear + 2 - 1960 }, (_, i) => String(thisYear + 1 - i))
  $effect(() => { st.kind; st.format = '' })
  const filtered = $derived(!!(st.genre || st.year || st.format || st.status || st.sort || st.hideListed))
  const clearFilters = () => { st.genre = st.year = st.format = st.status = st.sort = ''; st.hideListed = false }

  let items = $state<{ title: string; image: string | null; url: string; id?: number; score?: number | null }[]>([])
  let page = $state(1)
  let hasNext = $state(false)
  let loading = $state(false)
  let error = $state('')
  let limit = $state(60)
  let box: HTMLInputElement | undefined = $state()
  let gen = 0
  // titles the user hid never show here; the window draws 60 at a time and asks for more as you scroll
  const visible = $derived(items.filter((i) => !i.id || !isHidden(st.kind, i.id)))

  const mine = $derived(data.sources.filter((s) => s.kind === st.kind))
  $effect(() => { if (st.src !== 'anilist' && !mine.some((s) => s.id === st.src)) st.src = 'anilist' })
  $effect(() => { nav.focusSearch; box?.focus(); box?.select() })

  let fixedFor = $state('')
  async function run(reset: boolean) {
    const my = ++gen
    if (reset) { items = []; page = 1; hasNext = false; limit = 60 }
    loading = true
    error = ''
    const q = st.q.trim()
    fixedFor = ''
    try {
      if (st.src === 'anilist') {
        if (q || filtered) {
          const p = reset ? 1 : page + 1
          const r = await api.browseFind({ kind: st.kind, search: q || undefined, genre: st.genre || undefined, year: st.year ? Number(st.year) : undefined, format: st.format || undefined, status: st.status || undefined, sort: st.sort || undefined, page: p })
          if (my !== gen) return
          let found = r.cards
          if (st.hideListed) found = found.filter((c) => !entryFor(c.media.id, c.media.kind))
          // titles already on your list come first, in the order AniList ranked them
          else if (q && !st.sort) found = [...found.filter((c) => entryFor(c.media.id, c.media.kind)), ...found.filter((c) => !entryFor(c.media.id, c.media.kind))]
          const add = found.map((c) => ({ title: c.media.title, image: c.media.cover_url, url: '', id: c.media.id, score: c.score }))
          items = reset ? add : [...items, ...add]
          page = p
          hasNext = r.has_next
        } else {
          const r = await api.trending(st.kind)
          if (my !== gen) return
          items = r.map((m) => ({ title: m.title, image: m.cover_url, url: '', id: m.id }))
          hasNext = false
        }
      } else {
        const p = reset ? 1 : page + 1
        let r = q ? await api.srcSearch(st.src, q, p) : st.mode === 'latest' ? await api.srcLatest(st.src, p) : await api.srcPopular(st.src, p)
        if (my !== gen) return
        // nothing as typed: ask AniList what was probably meant and search the source for that
        if (q && reset && r.entries.length === 0) {
          try {
            const guess = (await api.search(q, st.kind)).slice(0, 2)
            for (const g of guess) {
              if (g.title.toLowerCase() === q.toLowerCase()) continue
              const alt = await api.srcSearch(st.src, g.title, 1)
              if (my !== gen) return
              if (alt.entries.length) { r = alt; fixedFor = g.title; break }
            }
          } catch { /* keep the empty result */ }
        }
        const add = r.entries.map((e) => ({ title: e.title, image: e.image, url: e.url }))
        items = reset ? add : [...items, ...add]
        page = p
        hasNext = r.has_next && add.length > 0
      }
    } catch (e) {
      if (my === gen) error = errText(e)
    } finally {
      if (my === gen) loading = false
    }
  }

  // the window grows first; once it has shown everything loaded, the next page is fetched
  function more() {
    if (loading) return
    if (visible.length > limit) limit += 60
    else if (hasNext) run(false)
  }

  $effect(() => {
    st.kind; st.src; st.mode; st.genre; st.year; st.format; st.status; st.sort; st.hideListed
    const q = st.q
    const t = setTimeout(() => run(true), q.trim() ? 320 : 0)
    return () => clearTimeout(t)
  })

  const srcName = $derived(mine.find((s) => s.id === st.src)?.name ?? 'AniList')
  function open(i: (typeof items)[number]) {
    if (i.id) openMedia(i.id, st.kind)
    else openSource({ id: st.src, url: i.url, title: i.title, kind: st.kind, image: i.image })
  }
</script>

<div class="page">
  <div class="page-head">
    <h1>Browse</h1>
    <div class="seg">
      <button class:on={st.kind === 'anime'} aria-pressed={st.kind === 'anime'} onclick={() => (st.kind = 'anime')}>Anime</button>
      <button class:on={st.kind === 'manga'} aria-pressed={st.kind === 'manga'} onclick={() => (st.kind = 'manga')}>Manga</button>
    </div>
  </div>

  <div class="bar">
    <select class="field src" bind:value={st.src} aria-label="Where to browse">
      <option value="anilist">AniList (titles and tracking)</option>
      {#each mine as s}<option value={s.id}>{s.name} ({s.lang})</option>{/each}
    </select>
    <input class="field q" bind:this={box} placeholder="Search {st.kind} on {srcName}" aria-label="Search {st.kind} on {srcName}" bind:value={st.q} />
    {#if st.src !== 'anilist' && !st.q.trim()}
      <div class="seg">
        <button class:on={st.mode === 'popular'} aria-pressed={st.mode === 'popular'} onclick={() => (st.mode = 'popular')}>Popular</button>
        <button class:on={st.mode === 'latest'} aria-pressed={st.mode === 'latest'} onclick={() => (st.mode = 'latest')}>Latest</button>
      </div>
    {/if}
  </div>

  {#if st.src === 'anilist'}
    <div class="filters" role="group" aria-label="Filters">
      <select class="field" bind:value={st.genre} aria-label="Genre"><option value="">Any genre</option>{#each GENRES as g}<option value={g}>{g}</option>{/each}</select>
      <select class="field" bind:value={st.year} aria-label="Year"><option value="">Any year</option>{#each YEARS as y}<option value={y}>{y}</option>{/each}</select>
      <select class="field" bind:value={st.format} aria-label="Format"><option value="">Any format</option>{#each FORMATS as [v, l]}<option value={v}>{l}</option>{/each}</select>
      <select class="field" bind:value={st.status} aria-label="Status"><option value="">Any status</option>{#each STATUSES as [v, l]}<option value={v}>{l}</option>{/each}</select>
      <select class="field" bind:value={st.sort} aria-label="Sort by"><option value="">{st.q.trim() ? 'Your list first, then best match' : 'Most popular'}</option>{#each SORTS as [v, l]}<option value={v}>{l}</option>{/each}</select>
      <label class="chk"><input type="checkbox" bind:checked={st.hideListed} /> Hide my list</label>
      {#if filtered}<button class="btn ghost" onclick={clearFilters}>Clear filters</button>{/if}
    </div>
  {/if}

  {#if mine.length === 0 && st.src === 'anilist'}
    <p class="hint dim"><Icon name="source" size={15} /> No {st.kind} sources installed. <button class="btn ghost" onclick={() => go('settings')}>Add one in Settings</button></p>
  {/if}

  {#if error}
    <div class="empty panel">
      <Icon name="alert" size={22} />
      <h2>{srcName} didn’t answer</h2>
      <p class="err selectable">{error}</p>
      <button class="btn" onclick={() => run(true)}><Icon name="refresh" size={16} /> Try again</button>
    </div>
  {:else if loading && items.length === 0}
    <div class="grid">{#each Array(12) as _}<div class="skeleton" style="aspect-ratio: 2/3.3"></div>{/each}</div>
  {:else if !loading && visible.length === 0}
    <div class="empty"><h2>Nothing found</h2><p>{filtered ? 'Nothing fits those filters. Loosen one of them.' : 'Try a shorter title or another source.'}</p></div>
  {/if}

  {#if fixedFor && !loading}<p class="hint dim">Nothing matched exactly, so these are results for “{fixedFor}”.</p>{/if}
  <div class="grid" class:busy={loading && items.length > 0}>
    {#each visible.slice(0, limit) as i, n (n + i.title + i.url + (i.id ?? ''))}
      <Label mid={st.src === 'anilist' ? i.id : undefined} mkind={st.kind} title={i.title} image={i.image} caption={st.src === 'anilist' ? (st.kind === 'anime' ? 'Anime' : 'Manga') : srcName} score={i.score} onopen={() => open(i)} onplay={i.id ? () => playCard(i.id!, st.kind, i.title, i.image) : undefined} />
    {/each}
  </div>
  {#if visible.length > limit || hasNext}
    {#key `${limit}-${items.length}`}<div class="sentinel" use:near={more}></div>{/key}
  {/if}
  {#if hasNext}
    <div class="more"><button class="btn" onclick={() => run(false)} disabled={loading}>{loading ? 'Loading…' : 'Load more'}</button></div>
  {/if}
</div>

<style>
  .bar { display: flex; gap: var(--s3); margin-bottom: var(--s5); flex-wrap: wrap; }
  .src { width: 250px; }
  .q { flex: 1; min-width: 200px; }
  .filters { display: flex; gap: var(--s2); margin: calc(var(--s3) * -1) 0 var(--s5); flex-wrap: wrap; align-items: center; }
  .filters .field { width: auto; min-width: 8.5rem; }
  .chk { display: inline-flex; align-items: center; gap: var(--s2); font-size: 0.88rem; cursor: pointer; }
  .hint { display: flex; align-items: center; gap: var(--s2); margin-bottom: var(--s4); font-size: 0.88rem; }
  .busy { opacity: 0.6; transition: opacity 0.15s; }
  .sentinel { height: 1px; }
  .more { display: flex; justify-content: center; padding: var(--s5); }
</style>
