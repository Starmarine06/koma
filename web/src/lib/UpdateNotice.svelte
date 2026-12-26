<script lang="ts">
  import { onMount } from 'svelte'
  import * as api from './api'
  import { updateStatus, openExternal, type UpdateStatus } from './backup'

  // A quiet line that shows once per new release. It links to the release page and never downloads anything.
  let info = $state<UpdateStatus | null>(null)
  let dismissed = $state('')

  onMount(() => {
    api.settingGet('update_dismissed').then((v) => (dismissed = v ?? '')).catch(() => {})
    updateStatus().then((s) => (info = s)).catch(() => {})
  })

  const show = $derived(!!info?.newer && !!info.latest && info.latest.version !== dismissed)

  function dismiss() {
    if (!info?.latest) return
    dismissed = info.latest.version
    api.settingSet('update_dismissed', dismissed).catch(() => {})
  }
</script>

{#if show && info?.latest}
  <aside class="update" role="status">
    <span>Koma {info.latest.version} is out.</span>
    <button class="link" onclick={() => openExternal(info?.latest?.url ?? '')}>See what's new</button>
    <button class="x" aria-label="Dismiss" onclick={dismiss}>×</button>
  </aside>
{/if}

<style>
  .update {
    position: fixed; left: var(--s4); bottom: var(--s4); z-index: 40;
    display: flex; align-items: center; gap: var(--s3);
    padding: var(--s2) var(--s3); border-radius: var(--card);
    background: var(--panel); border: 1px solid var(--line);
    font-size: 0.84rem; color: var(--dim); box-shadow: 0 6px 20px rgb(0 0 0 / 0.25);
  }
  .link { background: none; border: 0; padding: 0; color: var(--accent); cursor: pointer; font: inherit; text-decoration: underline; }
  .x { background: none; border: 0; color: var(--dim); cursor: pointer; font-size: 1.1rem; line-height: 1; padding: 0 var(--s1, 4px); }
</style>
