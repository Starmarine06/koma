<script lang="ts">
  import * as api from './api'
  import Icon from './Icon.svelte'
  let show = $state(false)
  $effect(() => {
    api.settingGet('welcome_ack').then((v) => (show = v !== '1')).catch(() => {})
  })
  function ok() {
    show = false
    api.settingSet('welcome_ack', '1').catch(() => {})
  }
  function onKey(e: KeyboardEvent) { if (show && e.key === 'Enter') ok() }
</script>

<svelte:window onkeydown={onKey} />

{#if show}
  <div class="scrim">
    <div class="dlg panel" role="dialog" aria-modal="true" aria-labelledby="wt">
      <h2 id="wt" class="legend">Before you start</h2>
      <p>Koma is a player and reader. It doesn’t include any anime or manga, and it doesn’t point you to any.</p>
      <ul>
        <li><Icon name="source" size={16} /><span>You add sources yourself, from repos you choose to trust.</span></li>
        <li><Icon name="alert" size={16} /><span>You’re responsible for what those sources show and for following the rules where you live.</span></li>
        <li><Icon name="link" size={16} /><span>Your AniList login stays on this PC. Koma only talks to AniList and the sources you install.</span></li>
      </ul>
      <button class="btn primary" onclick={ok}>I understand</button>
    </div>
  </div>
{/if}

<style>
  .scrim { position: fixed; inset: 0; z-index: 80; background: oklch(0 0 0 / 0.55); display: grid; place-items: center; }
  .dlg { width: min(520px, 90vw); padding: var(--s6); display: grid; gap: var(--s4); box-shadow: var(--shadow); }
  h2 { font-size: 1.25rem; font-weight: 600; }
  p { color: var(--dim); line-height: 1.55; }
  ul { list-style: none; margin: 0; padding: 0; display: grid; gap: var(--s3); }
  li { display: flex; gap: var(--s3); align-items: flex-start; color: var(--dim); font-size: 0.92rem; }
  li :global(svg) { flex: none; margin-top: 2px; color: var(--accent); }
  .btn { justify-self: end; }
</style>
