<script lang="ts">
  import { invoke } from '@tauri-apps/api/core'
  import { listen } from '@tauri-apps/api/event'
  import TitleBar from './lib/TitleBar.svelte'
  import Icon from './lib/Icon.svelte'
  import Home from './lib/Home.svelte'
  import Library from './lib/Library.svelte'
  import Browse from './lib/Browse.svelte'
  import Downloads from './lib/Downloads.svelte'
  import Discover from './lib/Discover.svelte'
  import Chart from './lib/Chart.svelte'
  import Recap from './lib/Recap.svelte'
  import RateDialog from './lib/RateDialog.svelte'
  import EditListDialog from './lib/EditListDialog.svelte'
  import ContextMenu from './lib/ContextMenu.svelte'
  import HoverTip from './lib/HoverTip.svelte'
  import Films from './lib/Films.svelte'
  import FilmPage from './lib/FilmPage.svelte'
  import Settings from './lib/Settings.svelte'
  import MediaPage from './lib/MediaPage.svelte'
  import SourcePage from './lib/SourcePage.svelte'
  import PersonPage from './lib/PersonPage.svelte'
  import Reader from './lib/Reader.svelte'
  import Player from './lib/Player.svelte'
  import Toasts from './lib/Toasts.svelte'
  import Welcome from './lib/Welcome.svelte'
  import UpdateNotice from './lib/UpdateNotice.svelte'
  import ProfileLock from './lib/ProfileLock.svelte'
  import ConfirmDialog from './lib/ConfirmDialog.svelte'
  import { confirmState } from './lib/confirm.svelte'
  import { nav, pages, go, back, ahead, search, current, canBack, canAhead, type PageId } from './lib/nav.svelte'
  import { prefs, save, restoreFromDb } from './lib/theme.svelte'
  import { restore, session } from './lib/session.svelte'
  import { boot, data, refreshDownloads } from './lib/data.svelte'
  import { reader, closeReader } from './lib/readerstate.svelte'
  import { player, closePlayer } from './lib/playerstate.svelte'
  import { onPlayerEvent } from './lib/playback.svelte'
  import { watch, refreshWatch } from './lib/watch.svelte'
  import { toast } from './lib/toast.svelte'
  import { actionFor } from './lib/keys.svelte'
  import { initGamepad } from './lib/gamepad.svelte'
  import { swipe } from './lib/swipe'
  import { peekPoster } from './lib/flip'
  import { behavior } from './lib/behavior.svelte'

  let info = $state<{ version: string } | null>(null)
  const route = $derived(current())

  $effect(() => {
    restoreFromDb()
    restore()
    boot()
    initGamepad()
    refreshWatch()
    invoke<{ version: string }>('app_info').then((i) => (info = i)).catch(() => {})
    const offs: Promise<() => void>[] = [
      listen('downloads', () => refreshDownloads()),
      listen('koma-notes', async () => { await refreshWatch(); const n = watch.notes[0]; if (n) toast(n.title + ' — ' + n.body, 'ok', 7000) }),
      listen('koma-watch', () => refreshWatch()),
      listen<Parameters<typeof onPlayerEvent>[0]>('player', (e) => onPlayerEvent(e.payload)),
    ]
    return () => offs.forEach((p) => p.then((f) => f()))
  })

  function onKey(e: KeyboardEvent) {
    const t = e.target as HTMLElement | null
    const typing = !!t && (t.tagName === 'INPUT' || t.tagName === 'TEXTAREA' || t.isContentEditable)
    if (reader.open || (player.open && !player.pip) || confirmState.open) return // the reader, the player and a question on screen own the keyboard
    const id = actionFor('app', e)
    // plain keys (like "/" or Esc) must not fire while typing in a field
    const plain = !e.ctrlKey && !e.altKey && !e.metaKey
    if (id && !(typing && plain)) {
      e.preventDefault()
      if (id === 'search') search()
      else if (id === 'back') back()
      else if (id === 'forward') ahead()
      else if (id === 'sidebar') { prefs.sidebar = prefs.sidebar === 'full' ? 'compact' : 'full'; save() }
      else if (id.startsWith('go-')) go(id.slice(3) as Parameters<typeof go>[0])
      return
    }
    if (e.key === 'F5' || (e.ctrlKey && e.key.toLowerCase() === 'r') || e.key === 'F12') e.preventDefault()
  }

  function mouseNav(e: MouseEvent) {
    if (e.button === 3) { e.preventDefault(); back() }
    if (e.button === 4) { e.preventDefault(); ahead() }
  }
  function onWheel(e: WheelEvent) {
    if (!behavior.swipeBack || reader.open || (player.open && !player.pip)) return
    swipe(e, {
      canBack, canForward: canAhead,
      move: (dx) => { leaving = false; settle = false; pull = dx },
      release: () => { settle = true; pull = 0; setTimeout(() => (settle = false), 300) },
      back: () => commit(1, back),
      forward: () => commit(-1, ahead),
    })
  }

  // the page follows the swipe, then slides off the way it is going before the next one comes in
  let pull = $state(0)
  let leaving = $state(false)
  let settle = $state(false) // letting go early: spring back
  function commit(sign: 1 | -1, go: () => void) {
    leaving = true
    pull = sign * 160
    setTimeout(() => {
      go()
      leaving = false
      pull = 0
    }, 170)
  }

  // pages slide in: forward when something is opened, from the side when going back, a plain fade between the main tabs
  let dir = $state<'fwd' | 'back' | 'tab'>('tab')
  let seen = { n: nav.stack.length, page: current().page }
  $effect.pre(() => {
    const n = nav.stack.length
    const page = current().page
    dir = n > seen.n ? 'fwd' : n < seen.n && !(n === 1 && page !== seen.page) ? 'back' : 'tab'
    seen = { n, page }
  })
  const viewKey = $derived(JSON.stringify(route))
  // a poster is about to fly in from the card: the page itself only fades, so the poster's landing spot stays put
  const flown = $derived('media' in route && !!peekPoster(route.media.id))
  const fresh = $derived(watch.notes.filter((n) => !n.seen).length)
  const downloading = $derived(data.downloads.filter((d) => d.state === 'downloading' || d.state === 'queued').length)
</script>

<svelte:window onkeydown={onKey} onmouseup={mouseNav} onwheel={onWheel} />

<div class="app" class:compact={prefs.sidebar === 'compact'}>
  <TitleBar />
  <div class="body">
    <nav class="rail" aria-label="Main">
      {#each pages as p, i}
        <button class="item" class:active={route.page === p.id} onclick={() => go(p.id as PageId)}
          title="{p.label} (Ctrl+{i + 1})" aria-current={route.page === p.id ? 'page' : undefined}
          aria-label={p.label + (p.id === 'downloads' && downloading > 0 ? `, ${downloading} downloading` : p.id === 'discover' && fresh > 0 ? `, ${fresh} new updates` : '')}>
          <Icon name={p.icon} size={19} />
          <span class="text">{p.label}</span>
          {#if p.id === 'downloads' && downloading > 0}<b class="badge" aria-hidden="true">{downloading}</b>{/if}
          {#if p.id === 'discover' && fresh > 0}<b class="badge" aria-hidden="true">{fresh}</b>{/if}
        </button>
      {/each}
      <div class="foot">
        <button class="item user" onclick={() => go('settings')} title={session.user ? session.user.name : 'Sign in'}>
          <Icon name="user" size={19} />
          <span class="text">{session.user ? session.user.name : 'Sign in'}</span>
        </button>
        <button class="toggle" onclick={() => { prefs.sidebar = prefs.sidebar === 'full' ? 'compact' : 'full'; save() }}
          aria-label="Toggle sidebar width" title="Toggle sidebar width">
          <Icon name={prefs.sidebar === 'full' ? 'back' : 'forward'} size={15} />
          <span class="text legend">{info ? 'v' + info.version : ''}</span>
        </button>
      </div>
    </nav>
    <main>
      {#if 'media' in route || 'film' in route || 'source' in route || 'person' in route}
        <button class="up" onclick={back} aria-label="Back" title="Back (Esc)"><Icon name="back" size={16} /><span>Back</span></button>
      {/if}
      {#key viewKey}
      <div class="view {dir}" class:flown class:pulling={pull !== 0 || settle} class:settle class:leaving style:transform={pull || settle ? `translateX(${pull}px)` : undefined} style:opacity={pull || settle ? Math.max(0, 1 - Math.abs(pull) / (leaving ? 190 : 420)) : undefined}>
      {#if 'media' in route}
        <MediaPage id={route.media.id} kind={route.media.kind} />
      {:else if 'person' in route}
        {#key route.person.kind + route.person.id}<PersonPage kind={route.person.kind} id={route.person.id} name={route.person.name} />{/key}
      {:else if 'film' in route}
        <FilmPage imdb={route.film.imdb} kind={route.film.kind} />
      {:else if 'source' in route}
        <SourcePage s={route.source} />
      {:else if route.page === 'home'}
        <Home />
      {:else if route.page === 'library'}
        <Library />
      {:else if route.page === 'browse'}
        <Browse />
      {:else if route.page === 'discover'}
        <Discover />
      {:else if route.page === 'chart'}
        <Chart />
      {:else if route.page === 'films'}
        <Films />
      {:else if route.page === 'downloads'}
        <Downloads />
      {:else if route.page === 'recap'}
        <Recap />
      {:else}
        <Settings />
      {/if}
      </div>
      {/key}
      <div class="edge" class:fwd={pull < 0} style:opacity={Math.min(1, Math.abs(pull) / 70)} style:--s={0.6 + Math.min(0.4, Math.abs(pull) / 200)} aria-hidden="true"><Icon name={pull < 0 ? 'forward' : 'back'} size={20} /></div>
    </main>
  </div>
  {#if reader.open}<Reader onclose={closeReader} />{/if}
  {#if player.open}<Player onclose={closePlayer} />{/if}
  <RateDialog />
  <EditListDialog />
  <ContextMenu />
  <HoverTip />
  <Welcome />
  <UpdateNotice />
  <Toasts />
  <ConfirmDialog />
  <ProfileLock />
</div>

<style>
  .app { height: 100%; display: flex; flex-direction: column; background: var(--shell); }
  .body { flex: 1; display: grid; grid-template-columns: 232px 1fr; gap: 8px; padding: 0 8px 8px; min-height: 0; transition: grid-template-columns 0.2s cubic-bezier(0.22, 1, 0.36, 1); }
  .compact .body { grid-template-columns: 68px 1fr; }
  .rail { background: var(--rail); border-radius: 12px; padding: var(--s3) var(--s2); display: flex; flex-direction: column; gap: 2px; min-height: 0; }
  .item {
    position: relative; display: flex; align-items: center; gap: var(--s3); height: calc(2.35rem + (var(--d) - 1) * 0.8rem); padding: 0 var(--s3);
    border: 0; background: transparent; border-radius: 8px; color: var(--dim); cursor: pointer; text-align: left; font-size: 0.95rem; font-weight: 600;
    transition: background 0.15s, color 0.15s;
  }
  .item:hover { color: var(--text); }
  .item.active { background: var(--panel); color: var(--text); }
  .item.active :global(svg) { color: var(--accent); }
  .item :global(svg) { flex: none; }
  .text { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .compact .text { display: none; }
  .compact .item { justify-content: center; padding: 0; }
  .badge { margin-left: auto; font-family: var(--font-legend); font-size: 0.7rem; background: var(--accent); color: var(--on-accent); border-radius: 99px; padding: 0 7px; line-height: 1.3rem; }
  .compact .badge { position: absolute; top: 3px; right: 4px; padding: 0 5px; line-height: 1rem; }
  .foot { margin-top: auto; display: grid; gap: 2px; }
  .toggle {
    display: flex; align-items: center; gap: var(--s2); height: 1.9rem; padding: 0 var(--s3); border: 0; background: transparent; cursor: pointer;
    color: var(--faint); border-radius: var(--radius);
  }
  .up { position: sticky; top: 0; z-index: 5; display: inline-flex; align-items: center; gap: 6px; margin: var(--s3) 0 0 var(--s4); height: 1.9rem; padding: 0 var(--s3) 0 var(--s2); border: 0; border-radius: 99px; background: var(--panel); color: var(--dim); cursor: pointer; font-size: 0.85rem; }
  .up:hover { color: var(--text); background: var(--panel-2); }
  .toggle:hover { color: var(--text); background: var(--panel); }
  .compact .toggle { justify-content: center; padding: 0; }
  .view { animation: view-tab 0.22s var(--ease) backwards; }
  .view.fwd { animation: view-fwd 0.46s cubic-bezier(0.16, 1, 0.3, 1) backwards; }
  .view.fwd.flown { animation: view-tab 0.3s var(--ease) backwards; }
  .view.back { animation: view-back 0.4s cubic-bezier(0.16, 1, 0.3, 1) backwards; }
  /* while the fingers move the page tracks them 1:1; once they lift it eases back (or off) */
  .view.pulling { animation: none; transition: transform 0.28s var(--ease), opacity 0.28s; will-change: transform, opacity; }
  .view.pulling:not(.leaving) { transition: none; }
  .view.pulling.settle { transition: transform 0.3s var(--ease), opacity 0.3s; }
  .view.leaving { transition: transform 0.17s ease-in, opacity 0.17s; }
  @keyframes view-fwd { from { opacity: 0; transform: translateY(40px) scale(0.965); } }
  @keyframes view-back { from { opacity: 0; transform: translateX(-60px) scale(0.985); } }
  .edge { position: fixed; top: 50%; left: 252px; z-index: 60; width: 40px; height: 40px; margin-top: -20px; border-radius: 50%; display: grid; place-items: center; background: var(--panel-2); color: var(--text); box-shadow: 0 8px 22px oklch(0 0 0 / 0.5); pointer-events: none; opacity: 0; transform: scale(var(--s, 0.6)); }
  .compact .edge { left: 88px; }
  .edge.fwd { left: auto; right: 24px; }
  @keyframes view-tab { from { opacity: 0; } }
  @media (prefers-reduced-motion: reduce) { .view, .view.fwd, .view.back { animation: none; } }
  main {
    --glow: color-mix(in oklch, var(--accent) 24%, var(--bg));
    position: relative; isolation: isolate; overflow-y: auto; overflow-x: hidden; min-width: 0; border-radius: 12px; background-color: var(--bg);
  }
  /* the top glow scrolls with the page; a fixed-to-content background (attachment: local) repainted the whole page on every scroll */
  main::before {
    content: ''; position: absolute; inset: 0 0 auto 0; height: 380px; z-index: -1; pointer-events: none;
    background: linear-gradient(var(--glow), var(--bg));
  }
  :global([data-bg='flat']) main::before { display: none; }
  :global([data-bg='flat']) main { --glow: var(--bg); }
</style>
