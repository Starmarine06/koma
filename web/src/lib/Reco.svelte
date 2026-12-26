<script lang="ts">
  import * as api from './api'
  import Label from './Label.svelte'
  import Icon from './Icon.svelte'
  import { session, entryFor } from './session.svelte'
  import { history } from './history.svelte'
  import { openMedia } from './nav.svelte'
  import { playCard } from './playback.svelte'
  import { errText } from './util'
  import type { Tip } from './tipstate.svelte'
  import { statusBadge } from './cardinfo.svelte'
  import { toast } from './toast.svelte'
  import { isHidden } from './hidden.svelte'
  import { recoPrefs, hideShelf, muteGenre, isMutedGenre } from './recoprefs.svelte'

  let next = $state<api.Rec[]>([])
  let shelves = $state<api.Shelf[]>([])
  let undo = $state<{ id: number; title: string } | null>(null)
  let undoTimer: number | undefined
  let loading = $state(true)
  let error = $state('')
  let pick = $state(0)
  let loadedFor = 0
  // the last feed is kept (just what the cards need, a few dozen small rows) and shown at once while a fresh one loads
  const CACHE = 'koma.feed'
  const slim = (s: api.Shelf[]): api.Shelf[] => s.map((sh) => ({ ...sh, items: sh.items.map((r) => ({ ...r, why: undefined, item: { id: r.item.id, title: r.item.title, cover: r.item.cover, genres: r.item.genres.slice(0, 4), avg: r.item.avg, eps: r.item.eps, format: r.item.format, year: r.item.year, airing: r.item.airing, aired: r.item.aired } })) }))
  function paintCached(uid: number) {
    try {
      const c = JSON.parse(localStorage.getItem(CACHE) ?? 'null')
      if (c && c.uid === uid && Array.isArray(c.shelves) && c.shelves.length) shelves = c.shelves
    } catch { /* nothing cached yet */ }
  }

  // today's pick is stable, and "Another" walks down the shortlist
  const day = Math.floor(Date.now() / 86_400_000)
  const usable = (r: api.Rec) => !isHidden('anime', r.item.id) && !isMutedGenre(r.item.genres)
  const shortlist = $derived(next.filter(usable).slice(0, 5))
  const visibleShelves = $derived(shelves.filter((s) => !recoPrefs.shelves.some((h) => h.id === s.id)))
  const feature = $derived(shortlist.length ? shortlist[(day + pick) % shortlist.length] : null)

  async function load(refresh = false) {
    const u = session.user
    if (!u) return
    loading = !shelves.length
    error = ''
    // what was played most recently in Koma counts for more
    const recent: [number, number][] = history.items.filter((e) => e.kind === 'anime').slice(0, 10).map((e, i) => [e.id, Math.max(0.1, (1 - i * 0.1) * (0.5 + 0.5 * e.fraction))])
    try {
      next = await api.reco(u.id, 'next', recent, refresh)
      shelves = await api.recoFeed(u.id, recent, false)
      try { localStorage.setItem(CACHE, JSON.stringify({ uid: u.id, shelves: slim(shelves) })) } catch { /* storage full: skip */ }
    } catch (e) {
      error = errText(e)
    } finally {
      loading = false
    }
  }
  $effect(() => {
    const id = session.user?.id ?? 0
    if (id && id !== loadedFor) { loadedFor = id; paintCached(id); load() }
  })

  const open = (id: number) => { api.recoFeedback(id, 'open').catch(() => {}); openMedia(id, 'anime') }
  const play = (r: api.Rec) => { api.recoFeedback(r.item.id, 'open').catch(() => {}); playCard(r.item.id, 'anime', r.item.title, r.item.cover) }
  function dismiss(r: api.Rec) {
    api.recoFeedback(r.item.id, 'dismiss').catch(() => {})
    shelves = shelves.map((s) => ({ ...s, items: s.items.filter((x) => x.item.id !== r.item.id) })).filter((s) => s.items.length >= 3)
    next = next.filter((x) => x.item.id !== r.item.id)
    undo = { id: r.item.id, title: r.item.title }
    clearTimeout(undoTimer)
    undoTimer = window.setTimeout(() => (undo = null), 9000)
  }
  function restore() {
    if (!undo) return
    api.recoFeedback(undo.id, 'undo').catch(() => {})
    undo = null
    load(false)
  }
  const listed = (r: api.Rec) => entryFor(r.item.id, 'anime')
  const hide = (r: api.Rec) => ({ label: 'Not interested', run: () => dismiss(r) })
  const genreMutes = (r: api.Rec) => r.item.genres.slice(0, 2).map((g) => ({ label: `Mute ${g}`, run: () => { muteGenre(g); toast(`Won’t suggest ${g} picks. You can undo this in Settings.`, 'info', 6000) } }))
  const hideShelfNow = (sh: api.Shelf) => { hideShelf(sh.id, sh.title); toast(`Hid “${sh.title}”. Show it again in Settings.`, 'info', 6000) }
  const why = (r: api.Rec) => ({
    label: 'Why am I seeing this?',
    run: () => toast((r.why ?? []).filter((w) => w[0] !== 'daily shuffle').sort((a, b) => Math.abs(b[1]) - Math.abs(a[1])).slice(0, 4).map(([k, v]) => `${k} ${v >= 0 ? '+' : ''}${v.toFixed(2)}`).join(' · ') || reason(r), 'info', 7000),
  })
  const badge = (r: api.Rec) => statusBadge(r.item.airing, 'anime', r.item.aired ?? 0, r.item.eps || null)
  const tip = (r: api.Rec): Tip => ({
    title: r.item.title,
    match: r.matched,
    facts: [
      ['Status', badge(r)?.text.replace(' · ep', ' ·') ?? '—'],
      ['Format', r.item.format ? r.item.format.replaceAll('_', ' ').toLowerCase() : '—'],
      ['Episodes', r.item.airing === 'RELEASING' && r.item.aired ? `${r.item.aired} aired${r.item.eps ? ` of ${r.item.eps}` : ''}` : r.item.eps ? String(r.item.eps) : '—'],
      ['Year', r.item.year ? String(r.item.year) : '—'],
      ['AniList score', r.item.avg ? `${r.item.avg}%` : '—'],
    ],
    genres: r.item.genres.slice(0, 4),
    note: reason(r),
    noteKind: 'why',
  })

  const reason = (r: api.Rec) => (r.because.length ? `Because you watched ${r.because.join(' and ')}` : r.traits.length ? `Matches your taste for ${r.traits.slice(0, 3).join(', ')}` : 'Picked for you')
  const facts = (r: api.Rec) => [r.item.format?.replaceAll('_', ' '), r.item.eps ? `${r.item.eps} episodes` : null, r.item.year || null, r.item.avg ? `${r.item.avg}% on AniList` : null].filter(Boolean).join('  ·  ')
</script>

{#if session.user}
  {#if feature}
    <section class="new">
      <h2 class="sec legend">Start something new</h2>
      <div class="card panel">
        {#if feature.item.cover}<img src={api.img(feature.item.cover)} alt="" />{/if}
        <div class="body">
          <span class="m legend">{feature.matched}% match{feature.planned ? ' · on your plan to watch list' : ''}</span>
          <h3 class="selectable">{feature.item.title}</h3>
          <p class="dim">{facts(feature)}</p>
          <p class="why">{reason(feature)}</p>
          <div class="tags">{#each feature.item.genres.slice(0, 4) as g}<span class="chip">{g}</span>{/each}</div>
          <div class="acts">
            <button class="btn primary" onclick={() => open(feature.item.id)}><Icon name="play" size={16} /> Check it out</button>
            {#if shortlist.length > 1}<button class="btn" onclick={() => (pick += 1)}><Icon name="refresh" size={16} /> Another</button>{/if}
            <button class="btn ghost" onclick={() => dismiss(feature)}>Not interested</button>
          </div>
        </div>
      </div>
    </section>
  {:else if loading}
    <section class="new"><h2 class="sec legend">Start something new</h2><div class="skeleton" style="height: 220px"></div></section>
  {/if}

  {#if visibleShelves.length}
    {#each visibleShelves as sh (sh.id)}
      {@const items = sh.items.filter((x) => !listed(x) && !isHidden('anime', x.item.id) && !isMutedGenre(x.item.genres))}
      {#if items.length >= 3}
      <section>
        <div class="head">
          <h2 class="sec legend">{sh.title}</h2>
          <button class="btn ghost" onclick={() => hideShelfNow(sh)}>Hide this shelf</button>
        </div>
        <div class="shelf">
          {#each items as r (r.item.id)}
            <Label title={r.item.title} image={r.item.cover} caption="{r.matched}% match · {r.traits.slice(0, 2).join(', ')}" score={r.item.avg} onopen={() => open(r.item.id)} onplay={() => play(r)} mid={r.item.id} extra={[hide(r), why(r), ...genreMutes(r)]} badge={badge(r)} tip={tip(r)} />
          {/each}
        </div>
      </section>
      {/if}
    {/each}
  {:else if loading}
    <section><h2 class="sec legend">Recommended for you</h2><div class="shelf">{#each Array(8) as _}<div class="skeleton" style="aspect-ratio: 2/3.5"></div>{/each}</div></section>
  {:else if error}
    <p class="dim small">Couldn’t build recommendations right now. {error} <button class="btn ghost" onclick={() => load(true)}>Try again</button></p>
  {/if}
{/if}

{#if undo}
  <div class="undo" role="status"><span>Won’t suggest “{undo.title}” again.</span><button class="btn" onclick={restore}>Undo</button></div>
{/if}

<style>
  .sec { font-size: 1.35rem; font-weight: 800; letter-spacing: -0.01em; margin-bottom: var(--s3); font-family: var(--font-ui); text-transform: none; }
  .new { margin-bottom: var(--s5); }
  .head { display: flex; align-items: center; justify-content: space-between; gap: var(--s3); }
  .head .sec { margin-bottom: var(--s3); }
  .card { display: flex; gap: var(--s5); padding: var(--s4); align-items: center; }
  .card img { width: 150px; aspect-ratio: 2 / 3; object-fit: cover; border-radius: var(--radius); box-shadow: 0 14px 36px oklch(0 0 0 / 0.5); flex: none; }
  .body { display: grid; gap: var(--s2); min-width: 0; }
  .m { color: var(--accent); font-size: 0.8rem; }
  h3 { margin: 0; font-size: 1.5rem; }
  .why { margin: 0; font-size: 0.95rem; }
  .tags { display: flex; gap: var(--s2); flex-wrap: wrap; }
  .tags .chip { cursor: default; }
  .undo { position: fixed; left: 50%; bottom: 24px; transform: translateX(-50%); z-index: 40; display: flex; align-items: center; gap: var(--s4); padding: var(--s2) var(--s2) var(--s2) var(--s4); border-radius: 99px; background: var(--panel-2); box-shadow: 0 14px 36px oklch(0 0 0 / 0.5); font-size: 0.9rem; }
  .acts { display: flex; gap: var(--s3); margin-top: var(--s2); }
  .shelf { display: grid; grid-auto-flow: column; grid-auto-columns: var(--tile); gap: var(--s3); overflow-x: auto; padding: 2px 2px var(--s3); margin: 0 -2px; }
</style>
