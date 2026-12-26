<script lang="ts">
  import { nextIndex } from './next'
  import * as api from './api'
  import Icon from './Icon.svelte'
  import { entryFor } from './session.svelte'
  import { data, downloadFor } from './data.svelte'
  import { playEpisode, readChapter, downloadChapter, downloadResume, streamResume, type Ctx } from './playback.svelte'
  import { chapterNumber, fmtDate, errText, clock } from './util'
  import { reader, openReader } from './readerstate.svelte'
  import { toast } from './toast.svelte'
  import { askConfirm } from './confirm.svelte'
  import { loadFillers } from './fillers'
  import { tagFor, type EpisodeFlag } from './fillerlogic'

  let {
    sourceId, url, kind, title, media = null, malId = null, total = null, cover = null, hero = false, image = null,
  }: {
    sourceId: string; url: string; kind: api.Kind; title: string; media?: api.Media | null
    malId?: number | null; total?: number | null; cover?: string | null; hero?: boolean; image?: string | null
  } = $props()

  let detail = $state<api.Detail | null>(null)
  let error = $state('')
  let loading = $state(true)
  let resume = $state(0)
  let filter = $state('')
  let asc = $state(false)

  async function load() {
    loading = true
    error = ''
    detail = null
    try {
      detail = await api.srcDetail(sourceId, url)
    } catch (e) {
      error = errText(e)
    } finally {
      loading = false
    }
  }
  $effect(() => { sourceId; url; load() })

  const chapters = $derived(detail?.chapters ?? [])
  const progress = $derived(media ? (entryFor(media.id, kind)?.progress ?? 0) : 0)
  const nums = $derived(chapters.map((c, i) => chapterNumber(c, i, chapters.length)))
  // filler and recap badges, for anime with a MyAnimeList id only. Quietly nothing when the lookup fails.
  let fillers = $state<EpisodeFlag[]>([])
  $effect(() => {
    const want = kind === 'anime' ? malId : null
    loadFillers(want).then((f) => { if (want === (kind === 'anime' ? malId : null)) fillers = f })
  })
  // "next up" is the chapter right after what AniList says is finished
  const nextIdx = $derived(Math.max(0, nextIndex(chapters, nums, progress, media ? media.id : null, kind)))
  $effect(() => {
    resume = 0
    if (kind === 'anime' && chapters[nextIdx]) {
      // a downloaded episode is resumed under its shared download key (see playback.svelte.ts)
      const next = chapters[nextIdx]
      const dl = media ? downloadFor(media.id, 'anime', next.name) : undefined
      const done = dl && dl.state === 'done' ? dl : null
      const got = done ? downloadResume(done, sourceId, next.url) : streamResume(media?.id, sourceId, next)
      got.then((s) => (resume = s)).catch(() => {})
    }
  })

  const ctxFor = (i: number): Ctx => ({
    sourceId, media, malId, title, cover: cover ?? detail?.image ?? image, chapters, index: i, total,
  })
  const act = (i: number) => (kind === 'anime' ? playEpisode(ctxFor(i)) : readChapter(ctxFor(i)))
  const rows = $derived.by(() => {
    const q = filter.trim().toLowerCase()
    const idx = chapters.map((_, i) => i).filter((i) => !q || chapters[i].name.toLowerCase().includes(q))
    return asc ? idx.reverse() : idx
  })
  const verb = $derived(kind === 'anime' ? 'Play' : 'Read')
  const dlFor = (i: number) => (media ? downloadFor(media.id, kind, chapters[i].name) : data.downloads.find((d) => d.chapter === chapters[i].name && d.title === title))
  // unwatched and not downloaded yet, in list order
  const todo = (i: number) => !(media && nums[i] <= progress) && !dlFor(i)
  async function downloadUnwatched() {
    const list = chapters.map((_, i) => i).filter(todo)
    const unit = kind === 'anime' ? 'episodes' : 'chapters'
    if (list.length === 0) { toast('Nothing left to download here.', 'info'); return }
    if (list.length > 10 && !(await askConfirm(`Queue ${list.length} ${unit}? They go into the Downloads queue and take a while, and they need room on your drive.`, 'Download'))) return
    toast(`Queueing ${list.length} ${unit}`, 'info', 2500)
    // one at a time: each finds its stream first, then joins the queue
    for (const i of list) await downloadChapter(ctxFor(i), kind)
  }
</script>

{#if loading}
  <div class="loading">
    <div class="skeleton" style="height: 2.4rem; width: 14rem"></div>
    {#each Array(6) as _}<div class="skeleton" style="height: 2.6rem"></div>{/each}
  </div>
{:else if error}
  <div class="empty panel">
    <Icon name="alert" size={22} />
    <h2>This source couldn’t load that title</h2>
    <p class="selectable err">{error}</p>
    <p>Sources break when a site changes. Try again, pick another source, or update this one in Settings.</p>
    <button class="btn" onclick={load}><Icon name="refresh" size={16} /> Try again</button>
  </div>
{:else if detail}
  {#if hero}
    <div class="hero">
      {#if detail.image ?? image}<img src={api.img(detail.image ?? image)} alt="" />{/if}
      <div class="meta">
        <h1 class="selectable">{title}</h1>
        <p class="dim">{[detail.author, detail.status, `${chapters.length} ${kind === 'anime' ? 'episodes' : 'chapters'}`].filter(Boolean).join('  ·  ')}</p>
        <div class="tags">{#each detail.genres as g}<span class="chip">{g}</span>{/each}</div>
        {#if detail.description}<p class="desc selectable">{detail.description}</p>{/if}
      </div>
    </div>
  {/if}

  {#if chapters.length === 0}
    <div class="empty panel">
      <h2>No {kind === 'anime' ? 'episodes' : 'chapters'} listed</h2>
      <p>The source loaded the title but returned nothing to {verb.toLowerCase()}.</p>
    </div>
  {:else}
    <div class="tools">
      <button class="btn primary" onclick={() => act(nextIdx)}>
        <Icon name={kind === 'anime' ? 'play' : 'read'} size={16} />
        {resume > 5 ? `Resume ${chapters[nextIdx].name} at ${clock(resume)}` : `${progress > 0 || nextIdx !== chapters.length - 1 ? 'Continue' : 'Start'} · ${chapters[nextIdx].name}`}
      </button>
      <input class="field" placeholder="Filter" bind:value={filter} aria-label="Filter {kind === 'anime' ? 'episodes' : 'chapters'}" />
      <button class="btn" onclick={() => (asc = !asc)} title="Reverse order"><Icon name="rows" size={16} /> {asc ? 'Oldest first' : 'Newest first'}</button>
      <button class="btn" onclick={downloadUnwatched} title="Queue every unwatched {kind === 'anime' ? 'episode' : 'chapter'} for download"><Icon name="downloads" size={16} /> Download unwatched</button>
    </div>
    <ul class="list">
      {#each rows as i (chapters[i].url)}
        {@const c = chapters[i]}
        {@const dl = media ? downloadFor(media.id, kind, c.name) : data.downloads.find((d) => d.chapter === c.name && d.title === title)}
        {@const done = media && nums[i] <= progress}
        {@const label = tagFor(fillers, nums[i])}
        <li class:next={i === nextIdx} class:done>
          <button class="main" onclick={() => act(i)}>
            <span class="ico">{#if done}<Icon name="check" size={16} />{:else}<Icon name={kind === 'anime' ? 'play' : 'read'} size={14} />{/if}</span>
            <span class="name selectable">{c.name}</span>
            {#if label}<span class="tag legend">{label}</span>{/if}
            <span class="sub dim">{[c.scanlator, fmtDate(c.date)].filter(Boolean).join(' · ')}</span>
          </button>
          {#if dl}
            {#if dl.state === 'done'}
              <span class="tag ok legend">Offline</span>
            {:else if dl.state.startsWith('failed')}
              <span class="tag bad legend" title={dl.state}>Failed</span>
            {:else}
              <span class="tag legend">{dl.total ? `${dl.done}/${dl.total}` : 'Queued'}</span>
            {/if}
          {:else}
            <button class="btn ghost icon" title="Download" aria-label="Download {c.name}" onclick={() => downloadChapter(ctxFor(i), kind)}><Icon name="downloads" size={16} /></button>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
{/if}

<style>
  .loading { display: grid; gap: var(--s3); padding: var(--s4) 0; }
  .hero { display: flex; gap: var(--s5); margin-bottom: var(--s5); }
  .hero img { width: 200px; border-radius: calc(var(--radius) + 2px); border: 1px solid var(--line); align-self: flex-start; }
  h1 { font-size: 1.6rem; margin-bottom: var(--s2); }
  .tags { display: flex; flex-wrap: wrap; gap: var(--s2); margin: var(--s3) 0; }
  .tags .chip { cursor: default; }
  .desc { max-width: 70ch; line-height: 1.6; color: var(--dim); }
  .tools { display: flex; gap: var(--s3); align-items: center; margin: var(--s4) 0; flex-wrap: wrap; }
  .tools .field { flex: 1; min-width: 140px; max-width: 280px; }
  .list { list-style: none; margin: 0; padding: 0; display: grid; gap: 2px; }
  li { display: flex; align-items: center; border-radius: var(--radius); content-visibility: auto; contain-intrinsic-size: 44px; border: 1px solid transparent; }
  li:hover { background: var(--panel); }
  li.next { background: var(--accent-soft); border-color: color-mix(in oklch, var(--accent) 40%, transparent); }
  li.done .name { color: var(--faint); }
  .main { all: unset; box-sizing: border-box; flex: 1; display: flex; align-items: center; gap: var(--s3); padding: var(--s2) var(--s3); cursor: pointer; min-height: calc(2.4rem + (var(--d) - 1) * 0.7rem); min-width: 0; border-radius: var(--radius); }
  .main:focus-visible { outline: 2px solid var(--accent); outline-offset: -2px; }
  .ico { width: 20px; display: grid; place-items: center; color: var(--faint); flex: none; }
  li.done .ico { color: var(--st-completed); }
  li.next .ico { color: var(--accent); }
  .name { flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: 0.92rem; }
  .sub { font-size: 0.78rem; white-space: nowrap; }
  .tag { font-size: 0.7rem; padding: 2px 8px; border-radius: 99px; background: var(--panel-2); margin-right: var(--s3); color: var(--dim); }
  .tag.ok { color: var(--st-completed); }
  .tag.bad { color: var(--danger); }
</style>
