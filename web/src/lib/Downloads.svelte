<script lang="ts">
  import * as api from './api'
  import Icon from './Icon.svelte'
  import { data, refreshDownloads } from './data.svelte'
  import { openReader } from './readerstate.svelte'
  import { openPlayer } from './playerstate.svelte'
  import { toast } from './toast.svelte'
  import { askConfirm } from './confirm.svelte'
  import { errText, chapterNumber } from './util'
  import { onMount } from 'svelte'

  let dir = $state('')
  let limit = $state(2)
  onMount(() => {
    api.downloadsDir().then((d) => (dir = d)).catch(() => {})
    api.downloadConcurrency().then((n) => (limit = n)).catch(() => {})
    refreshDownloads()
  })

  async function open(d: api.Download) {
    try {
      if (d.kind === 'manga') {
        const files = await api.downloadFiles(d.id)
        if (files.length === 0) { toast('That download has no pages.', 'error'); return }
        // the reader takes a context; downloaded chapters need only a name and the local flag
        openReader({ sourceId: '', media: d.media_id ? { id: d.media_id, kind: d.kind, title: d.title, cover_url: d.cover } : null, malId: null, title: d.title, cover: d.cover,
          chapters: [{ name: d.chapter, url: '', date: null, scanlator: null }], index: 0, total: null }, { id: d.id, chapter: d.chapter })
      } else {
        // a show we know: queue all its finished downloads like a source's episode list, so progress, the score prompt,
        // previous/next and autoplay work exactly as they do for streams (the player finds each file by its name)
        if (d.media_id) {
          const media = { id: d.media_id, kind: d.kind, title: d.title, cover_url: d.cover }
          const mine = data.downloads.filter((x) => x.kind === 'anime' && x.media_id === d.media_id && x.state === 'done')
          const list = (mine.some((x) => x.id === d.id) ? mine : [...mine, d])
            .map((x, i) => ({ x, n: chapterNumber({ name: x.chapter } as api.Chapter, i, mine.length) }))
            .sort((a, b) => b.n - a.n)
          openPlayer({ sourceId: '', media, malId: null, title: d.title, cover: d.cover,
            chapters: list.map(({ x }) => ({ name: x.chapter, url: `dl:${x.id}`, date: null, scanlator: null })),
            index: Math.max(0, list.findIndex(({ x }) => x.id === d.id)), total: null })
          return
        }
        // no AniList title behind it: plays on its own from the downloaded file
        openPlayer({ sourceId: '', media: d.media_id ? { id: d.media_id, kind: d.kind, title: d.title, cover_url: d.cover } : null, malId: null, title: d.title, cover: d.cover,
          chapters: [{ name: d.chapter, url: '', date: null, scanlator: null }], index: 0, total: null }, { id: d.id, chapter: d.chapter })
      }
    } catch (e) { toast(errText(e), 'error') }
  }
  async function remove(d: api.Download) {
    if (!(await askConfirm(`Delete ${d.chapter}? You'd have to download it again to watch or read it offline.`))) return
    await api.downloadRemove(d.id).catch((e) => toast(errText(e), 'error'))
    refreshDownloads()
  }
  // runs one queue action; the backend sends the list again when it changes
  async function act(p: Promise<unknown>) {
    try { await p } catch (e) { toast(errText(e), 'error') }
    refreshDownloads()
  }
  async function setLimit(e: Event) {
    const raw = Math.round(Number((e.currentTarget as HTMLInputElement).value))
    try { limit = await api.downloadSetConcurrency(Number.isFinite(raw) ? raw : 2) } catch (err) { toast(errText(err), 'error') }
  }
  async function copyMagnet(d: api.Download) {
    const m = await api.downloadMagnet(d.id).catch(() => null)
    if (!m) { toast('No torrent link for this one.', 'info'); return }
    await navigator.clipboard.writeText(m).then(() => toast('Magnet link copied.', 'info', 2000)).catch(() => toast('Couldn’t copy.', 'error'))
  }

  const waiting = (d: api.Download) => d.state === 'queued'
  const paused = (d: api.Download) => d.state === 'paused'
  const failed = (d: api.Download) => d.state.startsWith('failed')
  const running = (d: api.Download) => d.state === 'downloading'
  const active = (d: api.Download) => running(d) || waiting(d) || paused(d)
  const pct = (d: api.Download) => (d.total ? Math.round((d.done / d.total) * 100) : d.done > 0 ? 100 : 0)
  // the order the queue starts waiting downloads in
  const queue = $derived(data.downloads.filter(waiting).sort((a, b) => a.prio - b.prio || a.id - b.id))
  const canPauseAll = $derived(data.downloads.some((d) => waiting(d) || running(d)))
  const canResumeAll = $derived(data.downloads.some(paused))
</script>

<div class="page">
  <div class="page-head">
    <h1>Downloads</h1>
    <button class="btn" onclick={() => api.openFolder('downloads')}><Icon name="folder" size={16} /> Open folder</button>
  </div>
  <p class="dim where selectable">{dir}</p>

  <div class="queue-bar">
    <label class="dim legend">
      Downloading at once
      <input class="field num" type="number" min="1" max="8" value={limit} onchange={setLimit} aria-label="Downloads at once" />
    </label>
    <button class="btn" disabled={!canPauseAll} onclick={() => act(api.downloadPauseAll())}>Pause all</button>
    <button class="btn" disabled={!canResumeAll} onclick={() => act(api.downloadResumeAll())}>Resume all</button>
  </div>

  {#if data.downloads.length === 0}
    <div class="empty panel">
      <h2>Nothing downloaded</h2>
      <p>Use the download button next to any episode or chapter. Downloads play and read without internet.</p>
    </div>
  {:else}
    <ul>
      {#each data.downloads as d (d.id)}
        <li class="panel">
          {#if d.cover}<img src={api.img(d.cover)} alt="" />{:else}<span class="ph"></span>{/if}
          <div class="info">
            <strong class="selectable">{d.title}</strong>
            <span class="dim selectable">{d.chapter}</span>
            {#if running(d)}
              <div class="meter"><span style="width: {pct(d)}%"></span></div>
              <small class="dim legend">{d.total ? `${d.done} / ${d.total}${d.kind === 'anime' ? '%' : ' pages'}` : 'Starting…'}</small>
            {:else if waiting(d)}
              <small class="dim legend">Waiting{queue.length > 1 ? ` · ${queue.indexOf(d) + 1} of ${queue.length} in line` : ''}</small>
            {:else if paused(d)}
              {#if d.done > 0 || d.total > 0}<div class="meter"><span style="width: {pct(d)}%"></span></div>{/if}
              <small class="dim legend">Paused</small>
            {:else if d.state === 'done'}
              <small class="ok legend">Ready offline</small>
            {:else}
              <small class="err selectable">{d.state.replace('failed: ', 'Failed: ')}</small>
            {/if}
          </div>
          <div class="acts">
            {#if d.state === 'done'}
              <button class="btn primary" onclick={() => open(d)}><Icon name={d.kind === 'anime' ? 'play' : 'read'} size={16} /> {d.kind === 'anime' ? 'Play' : 'Read'}</button>
            {:else if failed(d)}
              <button class="btn" onclick={() => act(api.downloadRetry(d.id))}>Retry</button>
            {:else if paused(d)}
              <button class="btn" onclick={() => act(api.downloadResume(d.id))}>Resume</button>
            {:else if running(d) || waiting(d)}
              {#if waiting(d) && queue.indexOf(d) > 0}
                <button class="btn ghost" onclick={() => act(api.downloadTop(d.id))}>Move to top</button>
              {/if}
              <button class="btn ghost" onclick={() => act(api.downloadPause(d.id))}>Pause</button>
            {/if}
            {#if d.kind === 'anime' && active(d)}
              <button class="btn ghost" onclick={() => copyMagnet(d)}>Copy magnet</button>
            {/if}
            {#if active(d)}
              <button class="btn ghost" onclick={() => act(api.downloadCancel(d.id))}><Icon name="stop" size={16} /> Cancel</button>
            {/if}
            {#if !active(d)}
              <button class="btn ghost icon danger" onclick={() => remove(d)} aria-label="Delete {d.chapter}" title="Delete"><Icon name="trash" size={16} /></button>
            {/if}
          </div>
        </li>
      {/each}
    </ul>
  {/if}
</div>

<style>
  .where { font-size: 0.8rem; margin: calc(var(--s2) * -1) 0 var(--s4); }
  .queue-bar { display: flex; align-items: center; gap: var(--s3); flex-wrap: wrap; margin-bottom: var(--s4); }
  .queue-bar label { display: flex; align-items: center; gap: var(--s2); }
  .num { width: 4.5rem; }
  ul { list-style: none; margin: 0; padding: 0; display: grid; gap: var(--s3); }
  li { display: flex; align-items: center; gap: var(--s4); padding: var(--s3); }
  li img, .ph { width: 44px; aspect-ratio: 2/3; object-fit: cover; border-radius: calc(var(--radius) - 2px); background: var(--panel-2); flex: none; }
  .info { display: grid; gap: 2px; flex: 1; min-width: 0; }
  .info strong, .info span { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .meter { height: 4px; background: var(--panel-2); border-radius: 99px; overflow: hidden; margin-top: var(--s1); max-width: 360px; }
  .meter span { display: block; height: 100%; background: var(--accent); transition: width 0.3s; }
  .ok { color: var(--st-completed); }
  .acts { display: flex; gap: var(--s2); flex-wrap: wrap; justify-content: flex-end; }
</style>
