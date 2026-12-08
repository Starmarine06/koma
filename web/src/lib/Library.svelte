<script lang="ts">
  import { playCard } from './playback.svelte'
  import Label from './Label.svelte'
  import { session, signIn } from './session.svelte'
  import { openMedia } from './nav.svelte'
  import type { Kind } from './api'

  let kind = $state<Kind>('anime')
  let status = $state('CURRENT')
  let q = $state('')
  let sort = $state<'title' | 'progress' | 'remaining'>('title')

  const statuses = [
    ['CURRENT', 'Current'], ['PLANNING', 'Planning'], ['COMPLETED', 'Completed'],
    ['PAUSED', 'Paused'], ['DROPPED', 'Dropped'], ['REPEATING', 'Repeating'],
  ]
  const ofKind = $derived(session.lists.filter((e) => e.media.kind === kind))
  const count = (s: string) => ofKind.filter((e) => e.status === s).length
  // 600+ titles in one go means 600 images in memory; draw 60 at a time and more as you scroll
  let limit = $state(60)
  $effect(() => { kind; status; q; sort; limit = 60 })
  function near(node: HTMLElement, more: () => void) {
    const io = new IntersectionObserver((e) => { if (e[0].isIntersecting) more() }, { rootMargin: '900px' })
    io.observe(node)
    return { destroy: () => io.disconnect() }
  }
  const shown = $derived.by(() => {
    const t = q.trim().toLowerCase()
    const list = ofKind.filter((e) => e.status === status && (!t || e.media.title.toLowerCase().includes(t)))
    if (sort === 'title') list.sort((a, b) => a.media.title.localeCompare(b.media.title))
    else if (sort === 'progress') list.sort((a, b) => b.progress - a.progress)
    else list.sort((a, b) => ((a.total ?? 9999) - a.progress) - ((b.total ?? 9999) - b.progress))
    return list
  })
</script>

<div class="page">
  <div class="page-head">
    <h1>Library</h1>
    {#if session.user}
      <input class="field" placeholder="Filter" bind:value={q} aria-label="Filter library" />
      <select class="field" bind:value={sort} aria-label="Sort">
        <option value="title">A to Z</option>
        <option value="progress">Most progress</option>
        <option value="remaining">Fewest left</option>
      </select>
    {/if}
  </div>
  {#if session.user}
    <div class="kinds" role="tablist">
      <button role="tab" aria-selected={kind === 'anime'} class:on={kind === 'anime'} onclick={() => (kind = 'anime')}>Anime <small>{session.lists.filter((e) => e.media.kind === 'anime').length}</small></button>
      <button role="tab" aria-selected={kind === 'manga'} class:on={kind === 'manga'} onclick={() => (kind = 'manga')}>Manga <small>{session.lists.filter((e) => e.media.kind === 'manga').length}</small></button>
    </div>
  {/if}

  {#if !session.user}
    <div class="empty panel">
      <h2>Sign in to see your lists</h2>
      <p>Library shows your AniList anime and manga by status. Sign-in happens in your browser and takes a few seconds.</p>
      <button class="btn primary" disabled={session.busy} onclick={signIn}>{session.busy ? 'Waiting for browser…' : 'Sign in to AniList'}</button>
    </div>
  {:else}
    <div class="chips">
      {#each statuses as [v, label]}
        <button class="chip" class:on={status === v} onclick={() => (status = v)}>{label} <small>{count(v)}</small></button>
      {/each}
    </div>
    {#if shown.length === 0}
      <div class="empty"><h2>{q ? 'No matches' : 'Nothing here'}</h2><p>{q ? 'Try a different filter.' : `No ${kind} marked ${status.toLowerCase()} on your AniList.`}</p></div>
    {/if}
    <div class="grid">
      {#each shown.slice(0, limit) as e (e.media.kind + e.media.id)}
        <Label mid={e.media.id} mkind={e.media.kind} title={e.media.title} image={e.media.cover_url} status={e.status} progress={e.progress} total={e.total} onopen={() => openMedia(e.media.id, e.media.kind)} onplay={() => playCard(e.media.id, e.media.kind, e.media.title, e.media.cover_url)} />
      {/each}
    </div>
    {#if shown.length > limit}{#key limit}<div class="more" use:near={() => (limit += 60)}></div>{/key}{/if}
  {/if}
</div>

<style>
  .more { height: 1px; }
  .kinds { display: flex; gap: var(--s5); margin: 0 0 var(--s4); border-bottom: 1px solid var(--line); }
  .kinds button { all: unset; cursor: pointer; padding: var(--s2) 0 var(--s3); font-size: 1.15rem; font-weight: 800; color: var(--faint); border-bottom: 3px solid transparent; margin-bottom: -1px; }
  .kinds button:hover { color: var(--text); }
  .kinds button.on { color: var(--text); border-bottom-color: var(--accent); }
  .kinds small { font-weight: 600; color: var(--dim); margin-left: 4px; }
  .chips { display: flex; gap: var(--s2); flex-wrap: wrap; margin-bottom: var(--s5); }
  .page-head .field { width: 180px; }
</style>
