<script lang="ts">
  import { listen } from '@tauri-apps/api/event'
  import * as api from './api'
  import Icon from './Icon.svelte'
  import FilmTile from './FilmTile.svelte'
  import Stars from './Stars.svelte'
  import { openFilm } from './nav.svelte'
  import { toast } from './toast.svelte'
  import { errText } from './util'
  import { near } from './near'
  import { askConfirm } from './confirm.svelte'

  const GENRES = ['Action', 'Adventure', 'Animation', 'Biography', 'Comedy', 'Crime', 'Documentary', 'Drama', 'Family', 'Fantasy', 'History', 'Horror', 'Music', 'Mystery', 'Romance', 'Sci-Fi', 'Sport', 'Thriller', 'War', 'Western']
  type Tab = 'find' | 'diary' | 'watchlist' | 'liked' | 'watched' | 'lists' | 'stats'
  const TABS: [Tab, string, string][] = [['find', 'Find', 'browse'], ['diary', 'Diary', 'diary'], ['watchlist', 'Watchlist', 'bookmark'], ['liked', 'Liked', 'heart'], ['watched', 'Watched', 'check'], ['lists', 'Lists', 'list'], ['stats', 'Stats', 'chart']]

  const st = $state({ tab: 'find' as Tab, kind: 'movie' as 'movie' | 'series', catalog: 'top' as 'top' | 'year', genre: '', q: '', year: '', listId: 0 })
  const thisYear = String(new Date().getFullYear())

  let tiles = $state<api.FilmTile[]>([])
  let shelf = $state<api.Film[]>([])
  let diary = $state<api.DiaryEntry[]>([])
  let lists = $state<api.FilmList[]>([])
  let listFilms = $state<api.Film[]>([])
  let stats = $state<api.FilmStats | null>(null)
  let loading = $state(false)
  let error = $state('')
  let skip = $state(0)
  let more = $state(false)
  // the grid draws 50 at a time; the next page is fetched once everything loaded so far is on screen
  let limit = $state(50)
  let gen = 0

  function grow() {
    if (loading || st.tab !== 'find') return
    if (tiles.length > limit) limit += 50
    else if (more) load(false)
  }

  async function load(reset = true) {
    const my = ++gen
    loading = true
    error = ''
    try {
      if (st.tab === 'find') {
        if (reset) { skip = 0; tiles = []; more = false; limit = 50 }
        const next = reset ? 0 : skip + 50
        const r = await api.filmBrowse({ kind: st.kind, catalog: st.catalog, genre: st.genre || undefined, search: st.q.trim() || undefined, skip: next })
        if (my !== gen) return
        tiles = reset ? r : [...tiles, ...r.filter((x) => !tiles.some((t) => t.imdb === x.imdb))]
        skip = next
        more = r.length >= 20 && !st.q.trim()
      } else if (st.tab === 'diary') {
        diary = await api.filmDiary(st.year || undefined)
      } else if (st.tab === 'watchlist' || st.tab === 'liked' || st.tab === 'watched') {
        shelf = await api.filmShelf(st.tab, st.kind)
      } else if (st.tab === 'lists') {
        lists = await api.filmLists()
        listFilms = st.listId ? await api.filmListItems(st.listId) : []
      } else {
        stats = await api.filmStats(st.year || thisYear)
      }
    } catch (e) {
      if (my === gen) error = errText(e)
    } finally {
      if (my === gen) loading = false
    }
  }

  $effect(() => {
    st.tab; st.kind; st.catalog; st.genre; st.year; st.listId
    const q = st.q
    const t = setTimeout(() => load(true), st.tab === 'find' && q.trim() ? 350 : 0)
    return () => clearTimeout(t)
  })

  // ---- diary grouping ----
  const months = $derived.by(() => {
    const out: { key: string; label: string; items: api.DiaryEntry[] }[] = []
    for (const d of diary) {
      const key = d.watched_on.slice(0, 7)
      let g = out.find((x) => x.key === key)
      if (!g) { g = { key, label: new Date(key + '-01T12:00:00').toLocaleDateString(undefined, { month: 'long', year: 'numeric' }), items: [] }; out.push(g) }
      g.items.push(d)
    }
    return out
  })
  const diaryYears = $derived.by(() => { const y = new Set<string>([thisYear]); for (const d of diary) y.add(d.watched_on.slice(0, 4)); return [...y].sort().reverse() })

  async function removeEntry(id: number) {
    if (!(await askConfirm('Remove this entry from your diary? Its rating and review go with it.'))) return
    await api.filmDiaryRemove(id)
    load(false)
  }

  // ---- lists ----
  let newName = $state('')
  async function createList() {
    if (!newName.trim()) return
    try { st.listId = await api.filmListCreate(newName); newName = ''; await load() } catch (e) { toast(errText(e), 'error') }
  }
  const openList = $derived(lists.find((l) => l.id === st.listId))
  async function deleteList(id: number, name: string) {
    if (!(await askConfirm(`Delete “${name}”? The titles stay in your diary and watchlist, only the list goes.`))) return
    await api.filmListEdit(id, { delete: true })
    st.listId = 0
    await load()
  }
  async function dropFromList(f: api.Film) {
    await api.filmListToggle(st.listId, f, false)
    await load()
  }

  // ---- import and export ----
  let importing = $state(false)
  let fileInput: HTMLInputElement | undefined = $state()
  let kindOfFile = $state('diary')
  let fileText = $state('')
  let fileName = $state('')
  let progress = $state<{ done: number; total: number } | null>(null)
  let report = $state<api.ImportReport | null>(null)
  $effect(() => { const off = listen<{ done: number; total: number }>('film-import', (e) => (progress = e.payload)); return () => { off.then((f) => f()) } })

  async function pick(e: Event) {
    const f = (e.currentTarget as HTMLInputElement).files?.[0]
    if (!f) return
    fileName = f.name
    fileText = await f.text()
    const n = f.name.toLowerCase()
    kindOfFile = n.includes('watchlist') ? 'watchlist' : n.includes('like') ? 'likes' : n.includes('rating') ? 'ratings' : n.includes('watched') ? 'watched' : 'diary'
    report = null
  }
  async function runImport() {
    if (!fileText) return
    progress = { done: 0, total: 0 }
    report = null
    try {
      report = await api.filmImport(fileText, kindOfFile)
      toast(`Imported ${report.imported} title${report.imported === 1 ? '' : 's'}`, 'ok')
      await load()
    } catch (e) { toast(errText(e), 'error') } finally { progress = null }
  }
  async function exportCsv() {
    try {
      const p = await api.filmExportSave()
      toast(`Saved ${p}`, 'ok', 7000)
      api.openFolder('downloads').catch(() => {})
    } catch (e) { toast(errText(e), 'error') }
  }

  // ---- Letterboxd profile (public feed, read-only) ----
  let lbUser = $state('')
  let lbName = $state('')
  let lbAt = $state(0)
  let lbBusy = $state(false)
  async function lbLoad() {
    lbUser = (await api.settingGet('lb_user').catch(() => null)) ?? ''
    lbName = lbUser
    lbAt = Number((await api.settingGet('lb_synced').catch(() => null)) ?? 0)
    if (lbUser && Date.now() / 1000 - lbAt > 3 * 3600) lbSync(lbUser, true)
  }
  async function lbSync(u: string, quiet = false) {
    lbBusy = true
    try {
      const r = await api.filmLbSync(u)
      lbUser = u.trim().replace(/^@/, ''); lbAt = Date.now() / 1000
      if (!quiet || r.imported) toast(r.imported ? `Synced ${r.imported} new from Letterboxd` : 'Letterboxd is up to date', 'ok')
      if (r.imported) await load()
    } catch (e) { toast(errText(e), 'error') } finally { lbBusy = false }
  }
  async function lbForget() { await api.filmLbForget(); lbUser = ''; lbName = ''; lbAt = 0 }
  $effect(() => { lbLoad() })

  const barMax = (a: number[]) => Math.max(1, ...a)
</script>

<div class="page">
  <div class="page-head">
    <h1>Films</h1>
    {#if st.tab === 'find' || st.tab === 'watchlist' || st.tab === 'liked' || st.tab === 'watched'}
      <div class="seg">
        <button class:on={st.kind === 'movie'} aria-pressed={st.kind === 'movie'} onclick={() => (st.kind = 'movie')}>Movies</button>
        <button class:on={st.kind === 'series'} aria-pressed={st.kind === 'series'} onclick={() => (st.kind = 'series')}>Series</button>
      </div>
    {/if}
    <button class="btn ghost" onclick={() => (importing = !importing)} aria-expanded={importing}><Icon name="upload" size={15} /> Import / export</button>
  </div>

  <div class="tabs" role="group" aria-label="Films view">
    {#each TABS as [id, label, icon]}
      <button aria-pressed={st.tab === id} class="tab" class:on={st.tab === id} onclick={() => (st.tab = id)}><Icon name={icon} size={15} /> {label}</button>
    {/each}
  </div>

  {#if importing}
    <div class="io panel">
      <div>
        <h2 class="legend">Import from Letterboxd</h2>
        <p class="dim">On Letterboxd, open Settings, then Data, then Export your data. Choose a CSV from the zip (diary, ratings, watched, watchlist or likes).</p>
        <div class="io-row">
          <button class="btn" onclick={() => fileInput?.click()}><Icon name="upload" size={15} /> Choose CSV…</button>
          <input bind:this={fileInput} type="file" accept=".csv,text/csv" onchange={pick} hidden tabindex="-1" />
          {#if fileName}<span class="dim">{fileName}</span>{/if}
          <select class="field" bind:value={kindOfFile} aria-label="What this file holds" disabled={!fileText}>
            <option value="diary">Diary (with dates)</option><option value="ratings">Ratings</option><option value="watched">Watched</option><option value="watchlist">Watchlist</option><option value="likes">Liked films</option>
          </select>
          <button class="btn primary" onclick={runImport} disabled={!fileText || !!progress}>{progress ? `Matching ${progress.done}/${progress.total}…` : 'Import'}</button>
        </div>
        {#if progress && progress.total}<div class="bar"><span style="width: {(progress.done / progress.total) * 100}%"></span></div>{/if}
        {#if report}
          <p class="ok-line">Imported {report.imported}{report.skipped ? `, skipped ${report.skipped} already logged` : ''}{report.not_found.length ? `, couldn’t match ${report.not_found.length}` : ''}.</p>
          {#if report.not_found.length}<details><summary class="dim">Titles that didn’t match</summary><p class="selectable dim nf">{report.not_found.join(' · ')}</p></details>{/if}
        {/if}
      </div>
      <div class="lb">
        <h2 class="legend">Letterboxd profile</h2>
        <p class="dim">Enter your username and Koma keeps your diary in step with your public profile, with no password. It reads your recent entries (the last ~50 your feed shows) and re-checks every few hours. Letterboxd doesn’t offer sign-in to other apps, so nothing is sent back; use the CSV export for that.</p>
        <div class="io-row">
          <input class="field" placeholder="username" bind:value={lbName} onkeydown={(e) => e.key === 'Enter' && lbName.trim() && lbSync(lbName)} aria-label="Letterboxd username" />
          <button class="btn primary" onclick={() => lbSync(lbName)} disabled={lbBusy || !lbName.trim()}>{lbBusy ? 'Syncing…' : lbUser ? 'Sync now' : 'Connect'}</button>
          {#if lbUser}<button class="btn ghost" onclick={lbForget}>Disconnect</button>{/if}
        </div>
        {#if lbUser && lbAt}<p class="dim small">Connected as {lbUser}. Last synced {new Date(lbAt * 1000).toLocaleString()}.</p>{/if}
      </div>
      <div>
        <h2 class="legend">Export</h2>
        <p class="dim">Your diary, ratings and reviews as a CSV Letterboxd can import. Saved to your downloads folder.</p>
        <button class="btn" onclick={exportCsv}><Icon name="downloads" size={15} /> Export CSV</button>
      </div>
    </div>
  {/if}

  {#if error}
    <div class="empty panel"><Icon name="alert" size={22} /><h2>Couldn’t load this</h2><p class="err selectable">{error}</p><button class="btn" onclick={() => load(true)}><Icon name="refresh" size={16} /> Try again</button></div>

  {:else if st.tab === 'find'}
    <div class="bar-row">
      <input class="field q" placeholder="Search {st.kind === 'movie' ? 'movies' : 'series'}" aria-label="Search {st.kind === 'movie' ? 'movies' : 'series'}" bind:value={st.q} />
      {#if !st.q.trim()}
        <div class="seg"><button class:on={st.catalog === 'top'} aria-pressed={st.catalog === 'top'} onclick={() => (st.catalog = 'top')}>Popular</button><button class:on={st.catalog === 'year'} onclick={() => (st.catalog = 'year')}>New</button></div>
        <select class="field" bind:value={st.genre} aria-label="Genre"><option value="">Any genre</option>{#each GENRES as g}<option value={g}>{g}</option>{/each}</select>
      {/if}
    </div>
    {#if loading && tiles.length === 0}
      <div class="grid">{#each Array(12) as _}<div class="skeleton" style="aspect-ratio: 2/3.3"></div>{/each}</div>
    {:else if tiles.length === 0}
      <div class="empty"><h2>Nothing found</h2><p>Try another title or genre.</p></div>
    {:else}
      <div class="grid" class:busy={loading}>{#each tiles.slice(0, limit) as t (t.imdb)}<FilmTile film={t} onopen={() => openFilm(t.imdb, t.kind)} />{/each}</div>
      {#if tiles.length > limit || more}
        {#key `${limit}-${tiles.length}`}<div class="sentinel" use:near={grow}></div>{/key}
      {/if}
      {#if more}<div class="more"><button class="btn" onclick={() => load(false)} disabled={loading}>{loading ? 'Loading…' : 'Load more'}</button></div>{/if}
    {/if}

  {:else if st.tab === 'diary'}
    <div class="bar-row">
      <p class="dim lead">Everything you’ve logged, newest first.</p>
      <select class="field" bind:value={st.year} aria-label="Year"><option value="">All years</option>{#each diaryYears as y}<option value={y}>{y}</option>{/each}</select>
    </div>
    {#if diary.length === 0 && !loading}
      <div class="empty panel"><h2>Your diary is empty</h2><p>Open any film or series and press Log to add what you watched, when, and what you thought.</p><button class="btn primary" onclick={() => (st.tab = 'find')}>Find something</button></div>
    {/if}
    {#each months as m (m.key)}
      <section class="month">
        <h2 class="legend">{m.label}</h2>
        <ul class="entries">
          {#each m.items as d (d.id)}
            <li class="entry">
              <span class="day">{Number(d.watched_on.slice(8, 10))}</span>
              <button class="poster" onclick={() => openFilm(d.film.imdb, d.film.kind)} aria-label={d.film.title}>{#if d.film.poster}<img src={api.img(d.film.poster)} alt="" loading="lazy" />{/if}</button>
              <button class="who" onclick={() => openFilm(d.film.imdb, d.film.kind)}>
                <strong>{d.film.title}</strong><small class="dim">{d.film.year ?? ''}{d.film.kind === 'series' ? ' · series' : ''}</small>
              </button>
              <Stars value={d.rating} size={15} />
              {#if d.rewatch}<span class="re dim" title="Rewatch"><Icon name="replay" size={14} /></span>{:else}<span class="re"></span>{/if}
              <span class="rev dim selectable">{d.review ?? ''}</span>
              <button class="btn icon ghost" onclick={() => removeEntry(d.id)} aria-label="Remove this entry" title="Remove entry"><Icon name="trash" size={15} /></button>
            </li>
          {/each}
        </ul>
      </section>
    {/each}

  {:else if st.tab === 'watchlist' || st.tab === 'liked' || st.tab === 'watched'}
    {#if shelf.length === 0 && !loading}
      <div class="empty panel">
        <h2>{st.tab === 'watchlist' ? 'Nothing on your watchlist' : st.tab === 'liked' ? 'No liked titles yet' : 'Nothing marked watched'}</h2>
        <p>{st.tab === 'watchlist' ? 'Press the bookmark on a film or series to save it for later.' : st.tab === 'liked' ? 'Press the heart on anything you love.' : 'Log or rate a title and it lands here.'}</p>
        <button class="btn primary" onclick={() => (st.tab = 'find')}>Find something</button>
      </div>
    {:else}
      <p class="dim count">{shelf.length} {shelf.length === 1 ? 'title' : 'titles'}</p>
      <div class="grid">{#each shelf as f (f.imdb)}<FilmTile film={f} onopen={() => openFilm(f.imdb, f.kind)} />{/each}</div>
    {/if}

  {:else if st.tab === 'lists'}
    {#if st.listId && openList}
      <div class="bar-row">
        <button class="btn ghost" onclick={() => (st.listId = 0)}><Icon name="back" size={15} /> All lists</button>
        <h2 class="listname selectable">{openList.name}</h2>
        <button class="btn danger" onclick={() => deleteList(openList.id, openList.name)}><Icon name="trash" size={15} /> Delete list</button>
      </div>
      {#if openList.description}<p class="dim selectable pad">{openList.description}</p>{/if}
      {#if listFilms.length === 0}
        <div class="empty panel"><h2>This list is empty</h2><p>Open a film or series and use “Add to list”.</p></div>
      {:else}
        <div class="grid">
          {#each listFilms as f (f.imdb)}
            <div class="inlist"><FilmTile film={f} onopen={() => openFilm(f.imdb, f.kind)} /><button class="x btn icon" onclick={() => dropFromList(f)} aria-label="Remove {f.title} from the list"><Icon name="close" size={14} /></button></div>
          {/each}
        </div>
      {/if}
    {:else}
      <div class="bar-row">
        <input class="field q" placeholder="Name a new list" aria-label="Name for a new list" bind:value={newName} onkeydown={(e) => e.key === 'Enter' && createList()} />
        <button class="btn primary" onclick={createList} disabled={!newName.trim()}><Icon name="plus" size={15} /> Create list</button>
      </div>
      {#if lists.length === 0 && !loading}
        <div class="empty"><h2>No lists yet</h2><p>Lists are for anything: a marathon, comfort films, best of 2026.</p></div>
      {/if}
      <div class="lists">
        {#each lists as l (l.id)}
          <button class="list panel" onclick={() => (st.listId = l.id)}>
            <span class="stack">{#each l.posters as p, i}<img src={api.img(p)} alt="" style="--i: {i}" loading="lazy" />{/each}{#if l.posters.length === 0}<span class="blank"></span>{/if}</span>
            <strong>{l.name}</strong><small class="dim">{l.count} {l.count === 1 ? 'title' : 'titles'}</small>
          </button>
        {/each}
      </div>
    {/if}

  {:else if stats}
    <div class="bar-row">
      <p class="dim lead">What you’ve watched, from your diary and ratings.</p>
      <select class="field" bind:value={st.year} aria-label="Year for the count"><option value="">{thisYear}</option>{#each Array.from({ length: 8 }, (_, i) => String(Number(thisYear) - i - 1)) as y}<option value={y}>{y}</option>{/each}</select>
    </div>
    <div class="nums">
      <div class="num panel"><strong>{stats.watched}</strong><small class="legend dim">Watched</small></div>
      <div class="num panel"><strong>{stats.this_year}</strong><small class="legend dim">Logged in {st.year || thisYear}</small></div>
      <div class="num panel"><strong>{stats.hours}</strong><small class="legend dim">Hours</small></div>
      <div class="num panel"><strong>{stats.average ?? '–'}</strong><small class="legend dim">Average rating</small></div>
      <div class="num panel"><strong>{stats.liked}</strong><small class="legend dim">Liked</small></div>
      <div class="num panel"><strong>{stats.watchlist}</strong><small class="legend dim">On watchlist</small></div>
    </div>
    <div class="charts">
      <section class="panel chart">
        <h2 class="legend">Ratings</h2>
        {#if stats.rated === 0}<p class="dim">Rate something to see the spread.</p>{:else}
          <div class="hist">
            {#each stats.histogram as n, i}
              <div class="col" title="{(i + 1) / 2} stars: {n}"><span class="v">{n || ''}</span><span class="b" style="height: {(n / barMax(stats.histogram)) * 100}%"></span><small class="dim">{(i + 1) % 2 ? '' : (i + 1) / 2}</small></div>
            {/each}
          </div>
        {/if}
      </section>
      <section class="panel chart">
        <h2 class="legend">Logged per year</h2>
        {#if stats.by_year.length === 0}<p class="dim">Log a viewing to start.</p>{:else}
          <ul class="hbars">
            {#each stats.by_year as [y, n]}<li><span>{y}</span><i style="width: {(n / Math.max(...stats.by_year.map((x) => x[1]))) * 100}%"></i><b>{n}</b></li>{/each}
          </ul>
        {/if}
      </section>
      <section class="panel chart">
        <h2 class="legend">Top genres</h2>
        {#if stats.top_genres.length === 0}<p class="dim">Genres show once you’ve watched a few things.</p>{:else}
          <ul class="hbars">
            {#each stats.top_genres as [g, n]}<li><span>{g}</span><i style="width: {(n / stats.top_genres[0][1]) * 100}%"></i><b>{n}</b></li>{/each}
          </ul>
        {/if}
      </section>
    </div>
  {/if}
</div>

<style>
  .tabs { display: flex; gap: 2px; border-bottom: 1px solid var(--line); margin-bottom: var(--s5); overflow-x: auto; overflow-y: hidden; }
  .tab { display: inline-flex; align-items: center; gap: var(--s2); border: 0; background: transparent; cursor: pointer; height: 2.3rem; padding: 0 var(--s4); color: var(--dim); font-size: 0.9rem; border-bottom: 2px solid transparent; margin-bottom: -1px; white-space: nowrap; }
  .tab:hover { color: var(--text); }
  .tab.on { color: var(--text); border-bottom-color: var(--accent); }
  .tab.on :global(svg) { color: var(--accent); }
  .bar-row { display: flex; gap: var(--s3); margin-bottom: var(--s5); flex-wrap: wrap; align-items: center; }
  .q { flex: 1; min-width: 200px; }
  .lead { margin-right: auto; font-size: 0.88rem; }
  .busy { opacity: 0.6; transition: opacity 0.15s; }
  .sentinel { height: 1px; }
  .more { display: flex; justify-content: center; padding: var(--s5); }
  .count { font-size: 0.84rem; margin-bottom: var(--s3); }
  .pad { padding-bottom: var(--s4); }
  .small { font-size: 0.8rem; }
  .io { display: grid; grid-template-columns: 2fr 2fr 1fr; gap: var(--s6); padding: var(--s4) var(--s5); margin-bottom: var(--s5); }
  .io h2 { font-size: 0.8rem; color: var(--dim); margin-bottom: var(--s2); }
  .io p { font-size: 0.86rem; margin-bottom: var(--s3); max-width: 62ch; }
  .io-row { display: flex; gap: var(--s3); align-items: center; flex-wrap: wrap; }
  .bar { height: 5px; background: var(--panel-2); border-radius: 99px; overflow: hidden; margin-top: var(--s3); }
  .bar span { display: block; height: 100%; background: var(--accent); transition: width 0.2s; }
  .ok-line { margin-top: var(--s3); color: var(--st-completed); }
  .nf { font-size: 0.78rem; line-height: 1.6; margin-top: var(--s2); max-height: 8rem; overflow: auto; }
  .month { margin-bottom: var(--s5); }
  .month h2 { font-size: 0.78rem; color: var(--dim); padding: var(--s2) 0; border-bottom: 1px solid var(--line); margin-bottom: var(--s2); }
  .entries { list-style: none; margin: 0; padding: 0; }
  .entry { display: grid; grid-template-columns: 2rem 38px minmax(10rem, 18rem) auto 1.2rem 1fr auto; gap: var(--s3); align-items: center; padding: var(--s2) 0; border-bottom: 1px solid color-mix(in oklch, var(--line) 50%, transparent); }
  .day { font-family: var(--font-legend); font-size: 1.1rem; color: var(--faint); text-align: right; }
  .poster { all: unset; cursor: pointer; width: 38px; aspect-ratio: 2/3; border-radius: 4px; overflow: hidden; background: var(--panel-2); display: block; }
  .poster:focus-visible, .who:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
  .poster img { width: 100%; height: 100%; object-fit: cover; display: block; }
  .who { all: unset; cursor: pointer; display: grid; min-width: 0; }
  .who strong { font-weight: 600; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .who:hover strong { color: var(--accent); }
  .rev { font-size: 0.84rem; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .re { display: grid; place-items: center; }
  .listname { font-size: 1.1rem; margin-right: auto; }
  .inlist { position: relative; }
  .inlist .x { position: absolute; top: 6px; right: 6px; width: 1.7rem; height: 1.7rem; opacity: 0; background: oklch(0.12 0.01 var(--hue) / 0.8); border-color: transparent; color: #fff; }
  .inlist:hover .x, .inlist .x:focus-visible { opacity: 1; }
  .lists { display: grid; grid-template-columns: repeat(auto-fill, minmax(190px, 1fr)); gap: var(--s4); }
  .list { all: unset; box-sizing: border-box; display: grid; gap: 2px; padding: var(--s3); cursor: pointer; background: var(--panel); border: 1px solid var(--line); border-radius: calc(var(--radius) + 2px); transition: border-color 0.15s, transform 0.15s; }
  .list:hover { border-color: var(--faint); transform: translateY(-2px); }
  .list:focus-visible { outline: 2px solid var(--accent); }
  .stack { display: flex; height: 110px; margin-bottom: var(--s2); }
  .stack img { height: 100%; aspect-ratio: 2/3; object-fit: cover; border-radius: 5px; border: 1px solid var(--bg); margin-left: calc(var(--i) * -22px); }
  .stack img:first-child { margin-left: 0; }
  .blank { width: 74px; height: 100%; border-radius: 5px; background: var(--panel-2); }
  .nums { display: grid; grid-template-columns: repeat(auto-fit, minmax(130px, 1fr)); gap: var(--s3); margin-bottom: var(--s4); }
  .num { padding: var(--s3) var(--s4); display: grid; }
  .num strong { font-family: var(--font-legend); font-size: 1.9rem; font-weight: 600; line-height: 1.1; }
  .charts { display: grid; grid-template-columns: repeat(auto-fit, minmax(300px, 1fr)); gap: var(--s4); }
  .chart { padding: var(--s4) var(--s5); }
  .chart h2 { font-size: 0.78rem; color: var(--dim); margin-bottom: var(--s3); }
  .hist { display: grid; grid-template-columns: repeat(10, 1fr); gap: 4px; height: 140px; align-items: end; }
  .col { display: grid; grid-template-rows: 1rem 1fr 1rem; height: 100%; justify-items: center; align-items: end; }
  .col .b { width: 100%; background: var(--accent); border-radius: 3px 3px 0 0; min-height: 2px; opacity: 0.9; }
  .col .v { font-size: 0.7rem; color: var(--dim); }
  .hbars { list-style: none; margin: 0; padding: 0; display: grid; gap: 6px; }
  .hbars li { display: grid; grid-template-columns: 7rem 1fr 2rem; gap: var(--s3); align-items: center; font-size: 0.84rem; }
  .hbars i { display: block; height: 10px; background: var(--accent); border-radius: 99px; opacity: 0.85; min-width: 4px; }
  .hbars b { text-align: right; font-weight: 600; color: var(--dim); }
</style>
