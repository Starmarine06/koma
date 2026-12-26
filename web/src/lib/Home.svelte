<script lang="ts">
  import * as api from './api'
  import Label from './Label.svelte'
  import Reco from './Reco.svelte'
  import Icon from './Icon.svelte'
  import { session, signIn } from './session.svelte'
  import { data } from './data.svelte'
  import { openMedia, go } from './nav.svelte'
  import { errText } from './util'
  import { byRecent } from './recent.svelte'
  import { recentOf, dismissContinue, dismissedAfter } from './history.svelte'
  import { playCard } from './playback.svelte'
  import { behavior } from './behavior.svelte'
  import { isHidden } from './hidden.svelte'

  let trend = $state<api.Media[]>([])
  let tErr = $state('')
  let tLoading = $state(true)
  function loadTrend() {
    tErr = ''
    tLoading = true
    api.trending('anime').then((r) => (trend = r)).catch((e) => (tErr = errText(e))).finally(() => (tLoading = false))
  }
  $effect(() => { loadTrend() })

  const hour = new Date().getHours()
  const greeting = hour < 5 ? 'Still up' : hour < 12 ? 'Good morning' : hour < 18 ? 'Good afternoon' : 'Good evening'
  const shownTrend = $derived(trend.filter((m) => !isHidden(m.kind, m.id)))
  const hero = $derived(shownTrend[0])
  const rest = $derived(shownTrend.slice(1))
  const done = (k: 'anime' | 'manga', id: number) => session.lists.some((e) => e.media.id === id && e.media.kind === k && e.status === 'COMPLETED')
  const watched = $derived(recentOf('anime').filter((e) => !done('anime', e.id)))
  const read = $derived(recentOf('manga').filter((e) => !done('manga', e.id)))
  // titles from AniList only come back after AniList records something newer than the dismissal
  const fromList = (e: { media: { id: number; kind: api.Kind }; updated?: number }) => !dismissedAfter(e.media.kind, e.media.id, (e.updated ?? 0) * 1000)
  const current = $derived(byRecent(session.lists.filter((e) => e.status === 'CURRENT' && e.media.kind === 'anime' && fromList(e))))
  const reading = $derived(byRecent(session.lists.filter((e) => e.status === 'CURRENT' && e.media.kind === 'manga' && fromList(e))))
  const steps = $derived([
    { done: !!session.user, text: 'Sign in to AniList so your lists and progress show up', go: 'settings' as const, label: 'Sign in' },
    { done: data.sources.length > 0, text: 'Add a source repo and install a source', go: 'settings' as const, label: 'Add a source' },
    { done: false, text: 'Open a title, pick a source, and press play or read', go: 'browse' as const, label: 'Browse' },
  ])
</script>

<div class="page">
  <h1 class="hello">{greeting}{session.user ? `, ${session.user.name}` : ''}</h1>

  {#if hero}
    <section class="hero">
      <div class="blur" style="background-image: url({api.img(hero.cover_url)})"></div>
      <img class="poster" src={api.img(hero.cover_url)} alt="" />
      <div class="copy">
        <span class="legend tag">Trending now</span>
        <h2>{hero.title}</h2>
        <div class="acts">
          <button class="go" onclick={() => playCard(hero.id, hero.kind, hero.title, hero.cover_url)} aria-label="Play {hero.title}" title="Play"><Icon name="play" size={22} /></button>
          <button class="btn" onclick={() => openMedia(hero.id, hero.kind)}>Details</button>
          <button class="btn ghost" onclick={() => go('discover')}>More to watch</button>
        </div>
      </div>
    </section>
  {/if}

  {#if !session.user && session.ready}
    <section class="start panel">
      <h2>Get set up</h2>
      <ol>
        {#each steps as s, i}
          <li class:done={s.done}>
            <span class="n legend">{s.done ? '' : i + 1}{#if s.done}<Icon name="check" size={14} />{/if}</span>
            <span>{s.text}</span>
            {#if !s.done}
              <button class="btn" onclick={() => (i === 0 ? signIn() : go(s.go))}>{s.label}</button>
            {/if}
          </li>
        {/each}
      </ol>
    </section>
    {#if watched.length}
      <section>
        <h2 class="sec legend">Continue watching</h2>
        <div class="shelf">
          {#each watched as e (e.kind + e.id)}
            <Label mid={e.id} mkind={e.kind} title={e.title} image={e.cover} caption={e.label} fraction={e.fraction} onopen={() => openMedia(e.id, e.kind)} onplay={() => playCard(e.id, e.kind, e.title, e.cover)} onremove={() => dismissContinue(e.kind, e.id)} />
          {/each}
        </div>
      </section>
    {/if}
  {:else if session.user}
    <section>
      <h2 class="sec legend">Continue watching</h2>
      {#if watched.length}
        <div class="shelf">
          {#each watched as e (e.kind + e.id)}
            <Label mid={e.id} mkind={e.kind} title={e.title} image={e.cover} caption={e.label} fraction={e.fraction} onopen={() => openMedia(e.id, e.kind)} onplay={() => playCard(e.id, e.kind, e.title, e.cover)} onremove={() => dismissContinue(e.kind, e.id)} />
          {/each}
        </div>
      {:else if current.length === 0}
        <div class="empty panel"><h2>Nothing in progress</h2><p>Titles you mark as current on AniList show up here with an episode counter.</p>
          <button class="btn" onclick={() => go('browse')}>Browse titles</button></div>
      {:else}
        <div class="shelf">
          {#each current as e (e.media.kind + e.media.id)}
            <Label mid={e.media.id} mkind={e.media.kind} title={e.media.title} image={e.media.cover_url} status={e.status} progress={e.progress} total={e.total} onopen={() => openMedia(e.media.id, e.media.kind)} onplay={() => playCard(e.media.id, e.media.kind, e.media.title, e.media.cover_url)} onremove={() => dismissContinue(e.media.kind, e.media.id)} />
          {/each}
        </div>
      {/if}
    </section>
    {#if read.length}
      <section>
        <h2 class="sec legend">Continue reading</h2>
        <div class="shelf">
          {#each read as e (e.kind + e.id)}
            <Label mid={e.id} mkind={e.kind} title={e.title} image={e.cover} caption={e.label} onopen={() => openMedia(e.id, e.kind)} onplay={() => playCard(e.id, e.kind, e.title, e.cover)} onremove={() => dismissContinue(e.kind, e.id)} />
          {/each}
        </div>
      </section>
    {:else if reading.length}
      <section>
        <h2 class="sec legend">Continue reading</h2>
        <div class="shelf">
          {#each reading as e (e.media.kind + e.media.id)}
            <Label mid={e.media.id} mkind={e.media.kind} title={e.media.title} image={e.media.cover_url} status={e.status} progress={e.progress} total={e.total} onopen={() => openMedia(e.media.id, e.media.kind)} onplay={() => playCard(e.media.id, e.media.kind, e.media.title, e.media.cover_url)} onremove={() => dismissContinue(e.media.kind, e.media.id)} />
          {/each}
        </div>
      </section>
    {/if}
  {/if}

  {#if behavior.reco}<Reco />{/if}

  <section>
    <h2 class="sec legend">Trending anime</h2>
    {#if tErr}
      <p class="err">Couldn’t reach AniList. {tErr} <button class="btn ghost" onclick={loadTrend}><Icon name="refresh" size={15} /> Try again</button></p>
    {:else if tLoading}
      <div class="shelf">{#each Array(8) as _}<div class="skeleton" style="aspect-ratio: 2/3.5"></div>{/each}</div>
    {:else}
      <div class="shelf">
        {#each rest as m (m.id)}
          <Label mid={m.id} mkind={m.kind} title={m.title} image={m.cover_url} caption="Anime" onopen={() => openMedia(m.id, m.kind)} onplay={() => playCard(m.id, m.kind, m.title, m.cover_url)} />
        {/each}
      </div>
    {/if}
  </section>
</div>

<style>
  section { margin-bottom: var(--s6); }
  .hello { font-size: 1.9rem; font-weight: 800; letter-spacing: -0.02em; margin-bottom: var(--s5); }
  .sec { font-size: 1.35rem; font-weight: 800; letter-spacing: -0.01em; margin-bottom: var(--s3); font-family: var(--font-ui); text-transform: none; }
  .shelf { display: grid; grid-auto-flow: column; grid-auto-columns: var(--tile); gap: var(--s3); overflow-x: auto; padding: 2px 2px var(--s3); margin: 0 -2px; scroll-snap-type: x proximity; }
  .shelf > :global(*) { scroll-snap-align: start; }
  .hero { position: relative; display: flex; align-items: flex-end; gap: var(--s5); padding: var(--s6); min-height: 280px; border-radius: calc(var(--radius) + 6px); overflow: hidden; isolation: isolate; }
  .hero .blur { position: absolute; inset: -40px; z-index: -2; background-size: cover; background-position: center 25%; filter: blur(46px) saturate(1.3); opacity: 0.65; }
  .hero::after { content: ''; position: absolute; inset: 0; z-index: -1; background: linear-gradient(90deg, oklch(0 0 0 / 0.55), oklch(0 0 0 / 0.1)), linear-gradient(0deg, var(--bg), transparent 55%); }
  .poster { width: calc(var(--poster-min) * 1.1); aspect-ratio: 2 / 3; object-fit: cover; border-radius: var(--radius); box-shadow: 0 14px 36px oklch(0 0 0 / 0.55); flex: none; }
  .copy { display: grid; gap: var(--s3); min-width: 0; padding-bottom: var(--s2); }
  .tag { color: var(--accent); }
  .copy h2 { font-size: clamp(1.8rem, 3.4vw, 3rem); font-weight: 800; letter-spacing: -0.03em; line-height: 1.05; text-shadow: 0 2px 20px oklch(0 0 0 / 0.5); }
  .acts { display: flex; align-items: center; gap: var(--s3); margin-top: var(--s2); }
  .go { all: unset; cursor: pointer; width: 52px; height: 52px; border-radius: 50%; display: grid; place-items: center; background: var(--accent); color: var(--on-accent); transition: transform 0.15s; }
  .go:hover { transform: scale(1.06); }
  .go:focus-visible { outline: 2px solid var(--text); outline-offset: 3px; }
  .start { padding: var(--s5); max-width: 720px; }
  .start h2 { font-size: 1.1rem; margin-bottom: var(--s3); }
  ol { list-style: none; margin: 0; padding: 0; display: grid; gap: var(--s3); }
  li { display: flex; align-items: center; gap: var(--s4); }
  li span:nth-child(2) { flex: 1; color: var(--dim); }
  .n { width: 1.7rem; height: 1.7rem; display: grid; place-items: center; border-radius: 50%; background: var(--panel-2); font-size: 0.8rem; flex: none; }
  li.done .n { background: var(--st-completed); color: oklch(0.18 0.02 150); }
  li.done span:nth-child(2) { color: var(--faint); text-decoration: line-through; }
</style>
