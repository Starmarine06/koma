<script lang="ts">
  import { getCurrentWindow } from '@tauri-apps/api/window'
  import Icon from './Icon.svelte'
  import { nav, search } from './nav.svelte'
  import { hint } from './keys.svelte'

  const win = getCurrentWindow()
  let maximized = $state(false)

  async function sync() {
    try { maximized = await win.isMaximized() } catch { /* not in a window */ }
  }
  $effect(() => {
    sync()
    let un: (() => void) | undefined
    win.onResized(sync).then((u) => (un = u)).catch(() => {})
    return () => un?.()
  })
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<header class="bar" data-tauri-drag-region ondblclick={() => win.toggleMaximize()}>
  <div class="left" data-tauri-drag-region>
    <img class="logo" src="/favicon.svg" alt="" width="20" height="20" data-tauri-drag-region draggable="false" />
    <span class="mark legend" data-tauri-drag-region>Koma</span>
  </div>
  <button class="find" onclick={search} aria-label="Search" data-tick={nav.focusSearch}>
    <Icon name="browse" size={15} />
    <span>Search titles and sources</span>
    {#if hint('search')}<kbd>{hint('search')}</kbd>{/if}
  </button>
  <div class="ctl">
    <button aria-label="Minimize" onclick={() => win.minimize()}><Icon name="min" size={14} stroke={1.5} /></button>
    <button aria-label={maximized ? 'Restore' : 'Maximize'} onclick={() => win.toggleMaximize()}>
      <Icon name={maximized ? 'restore' : 'max'} size={14} stroke={1.5} />
    </button>
    <button class="x" aria-label="Close" onclick={() => win.close()}><Icon name="close" size={16} stroke={1.5} /></button>
  </div>
</header>

<style>
  .bar {
    height: 40px; display: grid; grid-template-columns: 1fr minmax(240px, 420px) 1fr; align-items: center;
    background: var(--shell); flex: none;
  }
  .left { display: flex; align-items: center; gap: 2px; padding-left: var(--s4); height: 100%; }
  .logo { margin-right: var(--s2); border-radius: 5px; pointer-events: none; }
  .mark { font-size: 0.95rem; font-weight: 700; letter-spacing: 0.14em; color: var(--accent); margin-right: var(--s4); }
  .find {
    display: flex; align-items: center; gap: var(--s2); height: 28px; padding: 0 var(--s3); border-radius: 99px; height: 32px;
    background: var(--panel); border: 1px solid transparent; color: var(--faint); cursor: pointer; font-size: 0.82rem; min-width: 0;
  }
  .find:hover { border-color: var(--line); color: var(--dim); background: var(--panel-2); }
  .find span { flex: 1; text-align: left; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  kbd { font-family: var(--font-legend); font-size: 0.68rem; letter-spacing: 0.06em; padding: 1px 6px; border-radius: 4px; border: 1px solid var(--line); color: var(--faint); }
  .ctl { display: flex; justify-content: flex-end; height: 100%; }
  .ctl button {
    width: 46px; height: 100%; border: 0; background: transparent; color: var(--dim); display: grid; place-items: center; cursor: pointer;
  }
  .ctl button:hover { background: var(--panel-2); color: var(--text); }
  .ctl .x:hover { background: oklch(0.58 0.2 25); color: #fff; }
</style>
