<script lang="ts">
  import { confirmState, answer } from './confirm.svelte'
  let box: HTMLElement | undefined = $state()
  // the safe choice gets focus, so a stray Enter doesn't delete anything
  $effect(() => { if (confirmState.open) box?.querySelector<HTMLButtonElement>('.keep')?.focus() })
  function key(e: KeyboardEvent) {
    if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); answer(false) }
  }
</script>

{#if confirmState.open}
  <div class="scrim" role="presentation" onmousedown={(e) => e.target === e.currentTarget && answer(false)}>
    <div class="dlg panel" role="alertdialog" aria-modal="true" aria-labelledby="cf-msg" tabindex="-1" bind:this={box} onkeydown={key}>
      <p id="cf-msg">{confirmState.message}</p>
      <div class="acts">
        <button class="btn keep" onclick={() => answer(false)}>Keep it</button>
        <button class="btn danger" onclick={() => answer(true)}>{confirmState.ok}</button>
      </div>
    </div>
  </div>
{/if}

<style>
  .scrim { position: fixed; inset: 0; z-index: 85; background: oklch(0 0 0 / 0.55); display: grid; place-items: center; animation: fade 0.15s; }
  .dlg { width: min(420px, 90vw); padding: var(--s5); display: grid; gap: var(--s4); box-shadow: var(--shadow); outline: none; animation: pop 0.2s var(--ease); }
  p { margin: 0; line-height: 1.5; }
  .acts { display: flex; gap: var(--s3); justify-content: flex-end; }
  .btn.danger { border-color: var(--danger); color: var(--danger); }
  .btn.danger:hover:not(:disabled) { background: var(--danger); color: var(--bg); }
</style>
