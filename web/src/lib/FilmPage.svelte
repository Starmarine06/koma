<script lang="ts">
  import * as api from './api'
  import Icon from './Icon.svelte'
  import Stars from './Stars.svelte'
  import { openSource } from './nav.svelte'
  import { data } from './data.svelte'
  import { toast } from './toast.svelte'
  import { errText, isoToday } from './util'
  import { resolveSource } from './resolve'
  import { openPlayer } from './playerstate.svelte'

  let { imdb, kind }: { imdb: string; kind: 'movie' | 'series' } = $props()

  let d = $state<api.FilmDetail | null>(null)
  let error = $state('')
  let season = $state(1)
  let inLists = $state<number[]>([])
  let lists = $state<api.FilmList[]>([])
  let showLists = $state(false)
  let review = $state('')
  let reviewDirty = $state(false)

  // log form
  let logging = $state(false)
  let lDate = $state(isoToday())
  let lRating = $state<number | null>(null)
  let lRewatch = $state(false)
  let lReview = $state('')
  let lTags = $state('')

  const meta = $derived<api.FilmMeta | null>(d ? { imdb: d.imdb, kind: d.kind, title: d.title, year: d.year, poster: d.poster, runtime: d.runtime, genres: d.genres } : null)

  async function load() {
    d = null; error = ''
    try {
      d = await api.filmDetail(imdb, kind)
      season = d.episodes.find((e) => e.season > 0)?.season ?? d.episodes[0]?.season ?? 1
      review = d.review ?? ''
      reviewDirty = false
      lRating = d.rating
      inLists = await api.filmInLists(imdb)
      lists = await api.filmLists()
    } catch (e) { error = errText(e) }
  }
  $effect(() => { imdb; kind; load() })

  async function patch(p: api.FilmPatch) {
    if (!meta || !d) return
    try {
      const f = await api.filmSet(meta, p)
      d = { ...d, ...f }
    } catch (e) { toast(errText(e), 'error') }
  }
  const flip = (k: 'watched' | 'liked' | 'watchlist') => d && patch({ [k]: !d[k] })
  const refreshDiary = async () => { if (d) d = { ...d, diary: (await api.filmDiary()).filter((x) => x.film.imdb === imdb) } }

  async function saveLog() {
    if (!meta) return
    try {
      await api.filmLog(meta, lDate, lRating, lRewatch, lReview || null, lTags || null)
      toast(`Logged ${meta.title}`, 'ok')
      logging = false
      lReview = ''; lTags = ''; lRewatch = false
      const f = (await api.filmShelf('all')).find((x) => x.imdb === imdb)
      if (f && d) d = { ...d, ...f }
      review = d?.review ?? ''
      await refreshDiary()
    } catch (e) { toast(errText(e), 'error') }
  }
  async function saveReview() {
    await patch({ review: review.trim() || null })
    reviewDirty = false
    toast('Review saved', 'ok')
  }
  async function toggleList(l: api.FilmList) {
    if (!meta) return
    const has = inLists.includes(l.id)
    try {
      await api.filmListToggle(l.id, meta, !has)
      inLists = has ? inLists.filter((x) => x !== l.id) : [...inLists, l.id]
      lists = await api.filmLists()
    } catch (e) { toast(errText(e), 'error') }
  }
  let newList = $state('')
  async function makeList() {
    if (!newList.trim() || !meta) return
    try {
      const id = await api.filmListCreate(newList)
      await api.filmListToggle(id, meta, true)
      newList = ''
      inLists = [...inLists, id]
      lists = await api.filmLists()
    } catch (e) { toast(errText(e), 'error') }
  }

  // finding it in the user's own sources
  let looking = $state('')
  let found = $state<api.Entry | null>(null)
  let foundSrc = $state('')
  let notFound = $state(false)
  const haveSources = $derived(data.sources.some((s) => s.kind === 'anime'))
  async function findToWatch() {
    if (!d) return
    looking = '…'; found = null; notFound = false
    try {
      const { hit } = await resolveSource('anime', [d.title, d.year ? `${d.title} ${d.year}` : d.title], { onTry: (n) => (looking = n) })
      if (hit) { found = hit.entry; foundSrc = hit.source.id } else notFound = true
    } catch (e) { toast(errText(e), 'error') } finally { looking = '' }
  }
  // Stremio stream addons answer by IMDb id, so no title search is needed
  const stremio = $derived(data.sources.filter((s) => s.format === 'stremio'))
  let streaming = $state(false)
  async function playImdb(chapters: api.Chapter[], index: number) {
    if (!d || streaming) return
    streaming = true
    let lastErr = ''
    try {
      for (const s of stremio) {
        try {
          const v = await api.srcVideos(s.id, chapters[index].url)
          if (v.length) {
            openPlayer({ sourceId: s.id, media: null, malId: null, title: d.title, cover: d.poster, chapters, index, total: null })
            return
          }
        } catch (e) { lastErr = errText(e) }
      }
      toast(lastErr || 'None of your Stremio addons has streams for this.', 'error', 6000)
    } finally { streaming = false }
  }
  const movieChapters = $derived<api.Chapter[]>(d ? [{ name: d.title, url: `movie/${d.imdb}`, date: null, scanlator: null }] : [])
  const srcName = (id: string) => data.sources.find((s) => s.id === id)?.name ?? 'source'

  const seasons = $derived([...new Set((d?.episodes ?? []).map((e) => e.season))])
  const eps = $derived((d?.episodes ?? []).filter((e) => e.season === season))
  const epChapters = $derived<api.Chapter[]>(eps.map((e) => ({ name: e.title ? `${e.number}. ${e.title}` : `Episode ${e.number}`, url: `series/${d?.imdb}:${e.season}:${e.number}`, date: null, scanlator: null })))
  const today = isoToday()
  const runtime = $derived(d?.runtime ? (d.runtime >= 60 ? `${Math.floor(d.runtime / 60)}h ${d.runtime % 60}m` : `${d.runtime}m`) : '')
</script>

<div class="page">
  {#if error}
    <div class="empty panel"><h2>Couldn’t load this title</h2><p class="err selectable">{error}</p><button class="btn" onclick={load}><Icon name="refresh" size={16} /> Try again</button></div>
  {:else if !d}
    <div class="hero"><div class="skeleton" style="width: 220px; aspect-ratio: 2/3"></div><div class="skeleton" style="flex:1; height: 14rem"></div></div>
  {:else}
    {#if d.background}<div class="back" style="background-image: url({api.img(d.background)})"></div>{/if}
    <div class="hero">
      {#if d.poster}<img class="poster" src={api.img(d.poster)} alt="" />{/if}
      <div class="meta">
        <h1 class="selectable">{d.title}</h1>
        <p class="dim line">
          {#if d.year}<span>{d.year}</span>{/if}
          {#if d.kind === 'series'}<span>Series</span>{/if}
          {#if runtime}<span>{runtime}</span>{/if}
          {#if d.imdb_rating}<span><Icon name="star" size={13} /> {d.imdb_rating} IMDb</span>{/if}
          {#if d.status}<span>{d.status.toLowerCase()}</span>{/if}
        </p>
        {#if d.director.length}<p class="dim selectable small">Directed by {d.director.join(', ')}</p>{/if}
        <div class="tags">{#each d.genres as g}<span class="chip">{g}</span>{/each}</div>
        <p class="desc selectable">{d.description ?? 'No description.'}</p>
        {#if d.cast.length}<p class="dim selectable small cast">With {d.cast.slice(0, 6).join(', ')}</p>{/if}

        <div class="acts">
          <button class="act" class:on={d.watched} onclick={() => flip('watched')} aria-pressed={d.watched}><Icon name="check" size={18} /><span>Watched</span></button>
          <button class="act like" class:on={d.liked} onclick={() => flip('liked')} aria-pressed={d.liked}><Icon name="heart" size={18} /><span>Like</span></button>
          <button class="act" class:on={d.watchlist} onclick={() => flip('watchlist')} aria-pressed={d.watchlist}><Icon name="bookmark" size={18} /><span>Watchlist</span></button>
          <div class="rate"><Stars value={d.rating} size={26} onchange={(v) => patch({ rating: v })} /><small class="dim">{d.rating ? `${d.rating} of 5` : 'Rate'}</small></div>
          <button class="btn primary" onclick={() => { logging = !logging; lRating = d?.rating ?? null }}><Icon name="diary" size={16} /> Log</button>
          <div class="pop">
            <button class="btn" onclick={() => (showLists = !showLists)} aria-expanded={showLists}><Icon name="list" size={16} /> Add to list</button>
            {#if showLists}
              <div class="menu panel" role="menu">
                {#each lists as l (l.id)}
                  <button class="item" role="menuitemcheckbox" aria-checked={inLists.includes(l.id)} onclick={() => toggleList(l)}>
                    <span class="tick">{#if inLists.includes(l.id)}<Icon name="check" size={14} />{/if}</span>{l.name}<small class="dim">{l.count}</small>
                  </button>
                {/each}
                <div class="newl"><input class="field" placeholder="New list" aria-label="Name for a new list" bind:value={newList} onkeydown={(e) => e.key === 'Enter' && makeList()} /><button class="btn icon" onclick={makeList} aria-label="Create list"><Icon name="plus" size={16} /></button></div>
              </div>
            {/if}
          </div>
        </div>

        {#if logging}
          <div class="log panel">
            <div class="log-row">
              <label>Date<input class="field" type="date" bind:value={lDate} max={today} /></label>
              <label>Rating<Stars value={lRating} size={24} onchange={(v) => (lRating = v)} /></label>
              <label class="chk"><input type="checkbox" bind:checked={lRewatch} /> Rewatch</label>
            </div>
            <textarea class="field" rows="3" placeholder="Add a review…" aria-label="Review" bind:value={lReview}></textarea>
            <input class="field" placeholder="Tags, separated by commas" aria-label="Tags, separated by commas" bind:value={lTags} />
            <div class="log-row"><button class="btn primary" onclick={saveLog} disabled={!lDate}>Save to diary</button><button class="btn ghost" onclick={() => (logging = false)}>Cancel</button></div>
          </div>
        {/if}
      </div>
    </div>

    <section class="blk">
      <h2 class="legend">Your review</h2>
      <textarea class="field rev" rows="3" placeholder="What did you think?" aria-label="Your review" bind:value={review} oninput={() => (reviewDirty = true)}></textarea>
      {#if reviewDirty}<button class="btn" onclick={saveReview}>Save review</button>{/if}
    </section>

    {#if d.diary.length}
      <section class="blk">
        <h2 class="legend">Your viewings</h2>
        <ul class="views">
          {#each d.diary as v (v.id)}
            <li><span>{v.watched_on}</span><Stars value={v.rating} size={14} />{#if v.rewatch}<small class="dim">rewatch</small>{/if}<span class="dim grow selectable">{v.review ?? ''}</span>
              <button class="btn icon ghost" onclick={async () => { await api.filmDiaryRemove(v.id); await refreshDiary() }} aria-label="Remove this viewing"><Icon name="trash" size={14} /></button></li>
          {/each}
        </ul>
      </section>
    {/if}

    <section class="blk">
      <h2 class="legend">Watch</h2>
      {#if stremio.length && d.kind === 'movie'}
        <button class="btn primary" onclick={() => playImdb(movieChapters, 0)} disabled={streaming}><Icon name="play" size={16} /> {streaming ? 'Finding streams…' : 'Play with Stremio addons'}</button>
      {/if}
      {#if !haveSources}
        <p class="dim">Install an anime or video source under Settings and Koma can look for this in it.</p>
      {:else if found}
        <button class="btn primary" onclick={() => found && openSource({ id: foundSrc, url: found.url, title: found.title, kind: 'anime', image: found.image })}><Icon name="play" size={16} /> Open “{found.title}” in {srcName(foundSrc)}</button>
      {:else}
        <button class="btn" onclick={findToWatch} disabled={!!looking}><Icon name="browse" size={16} /> {looking ? `Checking ${looking}…` : 'Find it in my sources'}</button>
        {#if notFound}<p class="dim pad">None of your sources has it. Try another source in Settings.</p>{/if}
      {/if}
    </section>

    {#if d.kind === 'series' && d.episodes.length}
      <section class="blk">
        <div class="eh"><h2 class="legend">Episodes</h2>
          <div class="seasons">{#each seasons as s}<button class="chip" class:on={season === s} aria-pressed={season === s} onclick={() => (season = s)}>{s === 0 ? 'Specials' : `Season ${s}`}</button>{/each}</div>
        </div>
        <ul class="eps">
          {#each eps as e (e.season + ':' + e.number)}
            <li class:future={e.released && e.released > today}>
              <span class="n">{e.number}</span><span class="grow selectable">{e.title || `Episode ${e.number}`}</span><small class="dim">{e.released ?? ''}</small>
              {#if stremio.length && !(e.released && e.released > today)}<button class="btn" onclick={() => playImdb(epChapters, eps.indexOf(e))} disabled={streaming} aria-label="Play episode {e.number}"><Icon name="play" size={14} /></button>{/if}
            </li>
          {/each}
        </ul>
      </section>
    {/if}
  {/if}
</div>

<style>
  .page { position: relative; }
  .back { position: absolute; inset: 0 0 auto 0; height: 340px; background-size: cover; background-position: center 20%; opacity: 0.16; mask-image: linear-gradient(#000, transparent); -webkit-mask-image: linear-gradient(#000, transparent); pointer-events: none; }
  .hero { position: relative; display: flex; gap: var(--s5); margin-bottom: var(--s6); }
  .poster { width: 220px; align-self: flex-start; border-radius: calc(var(--radius) + 2px); border: 1px solid var(--line); box-shadow: var(--shadow); }
  .meta { min-width: 0; flex: 1; }
  h1 { font-size: 1.8rem; margin-bottom: var(--s2); }
  .line { display: flex; gap: var(--s4); align-items: center; flex-wrap: wrap; }
  .line span { display: inline-flex; gap: 4px; align-items: center; }
  .small { font-size: 0.86rem; margin-top: var(--s1); }
  .tags { display: flex; flex-wrap: wrap; gap: var(--s2); margin: var(--s3) 0; }
  .tags .chip { cursor: default; }
  .desc { max-width: 72ch; line-height: 1.6; color: var(--dim); margin-bottom: var(--s2); }
  .cast { margin-bottom: var(--s4); }
  .acts { display: flex; gap: var(--s3); align-items: center; flex-wrap: wrap; }
  .act { display: grid; justify-items: center; gap: 2px; width: 4.6rem; padding: var(--s2) 0; border-radius: var(--radius); border: 1px solid var(--line); background: var(--panel); cursor: pointer; color: var(--dim); font-size: 0.78rem; transition: background 0.15s, color 0.15s, border-color 0.15s; }
  .act:hover { color: var(--text); border-color: var(--faint); }
  .act.on { color: var(--on-accent); background: var(--accent); border-color: var(--accent); }
  .act.like.on { background: oklch(0.7 0.17 20); border-color: oklch(0.7 0.17 20); color: #fff; }
  .rate { display: grid; gap: 2px; padding: 0 var(--s3); }
  .pop { position: relative; }
  .menu { position: absolute; top: calc(100% + 6px); left: 0; z-index: 5; min-width: 240px; padding: var(--s2); display: grid; gap: 2px; box-shadow: var(--shadow); }
  .item { all: unset; box-sizing: border-box; display: flex; align-items: center; gap: var(--s2); padding: var(--s2) var(--s3); border-radius: calc(var(--radius) - 2px); cursor: pointer; font-size: 0.88rem; }
  .item small { margin-left: auto; }
  .item:hover { background: var(--panel-2); }
  .item:focus-visible { outline: 2px solid var(--accent); }
  .tick { width: 1rem; color: var(--accent); display: inline-grid; }
  .newl { display: flex; gap: var(--s2); padding-top: var(--s2); border-top: 1px solid var(--line); margin-top: var(--s1); }
  .newl .field { flex: 1; }
  .log { margin-top: var(--s4); padding: var(--s4); display: grid; gap: var(--s3); max-width: 560px; }
  .log-row { display: flex; gap: var(--s4); align-items: flex-end; flex-wrap: wrap; }
  .log label { display: grid; gap: 4px; font-size: 0.78rem; color: var(--dim); }
  .log .chk { display: flex; align-items: center; gap: var(--s2); flex-direction: row; font-size: 0.88rem; }
  textarea.field { height: auto; padding: var(--s2) var(--s3); resize: vertical; line-height: 1.5; }
  .blk { margin-bottom: var(--s6); position: relative; display: grid; gap: var(--s3); justify-items: start; }
  .blk h2 { font-size: 0.8rem; color: var(--dim); }
  .rev { width: 100%; max-width: 72ch; }
  .views { list-style: none; margin: 0; padding: 0; display: grid; gap: var(--s1); width: 100%; max-width: 72ch; }
  .views li { display: flex; gap: var(--s3); align-items: center; font-size: 0.88rem; padding: var(--s1) 0; border-bottom: 1px solid color-mix(in oklch, var(--line) 50%, transparent); }
  .grow { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .pad { padding-top: var(--s2); }
  .eh { display: flex; gap: var(--s4); align-items: center; flex-wrap: wrap; }
  .seasons { display: flex; gap: var(--s2); flex-wrap: wrap; }
  .eps { list-style: none; margin: 0; padding: 0; width: 100%; max-width: 72ch; }
  .eps li { display: flex; gap: var(--s3); align-items: center; padding: var(--s2) 0; border-bottom: 1px solid color-mix(in oklch, var(--line) 50%, transparent); font-size: 0.9rem; }
  .eps .n { width: 2rem; text-align: right; color: var(--faint); font-family: var(--font-legend); }
  .eps li.future { opacity: 0.55; }
</style>
