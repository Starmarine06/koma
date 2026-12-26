<script lang="ts">
  import { toasts, dismissToast } from './toast.svelte'
  import Icon from './Icon.svelte'
</script>

<div class="stack" aria-live="polite">
  {#each toasts as t (t.id)}
    <div class="toast {t.kind}" role={t.kind === 'error' ? 'alert' : 'status'}>
      <Icon name={t.kind === 'error' ? 'alert' : t.kind === 'ok' ? 'check' : 'link'} size={16} />
      <span>{t.msg}</span>
      <button class="x" onclick={() => dismissToast(t.id)} aria-label="Dismiss"><Icon name="close" size={14} /></button>
    </div>
  {/each}
</div>

<style>
  .stack { position: fixed; right: var(--s5); bottom: var(--s5); display: grid; gap: var(--s2); z-index: 90; max-width: min(460px, 80vw); }
  .toast {
    display: flex; gap: var(--s3); align-items: flex-start; padding: var(--s3) var(--s4); border-radius: var(--radius);
    background: var(--panel-2); border: 1px solid var(--line); box-shadow: var(--shadow); font-size: 0.88rem;
    animation: in 0.2s cubic-bezier(0.22, 1, 0.36, 1);
  }
  .toast > span { flex: 1; min-width: 0; }
  .toast :global(svg) { flex: none; margin-top: 2px; color: var(--accent); }
  .toast.error :global(svg) { color: var(--danger); }
  .toast.ok :global(svg) { color: var(--st-completed); }
  .x { all: unset; box-sizing: border-box; flex: none; cursor: pointer; width: 1.4rem; height: 1.4rem; display: grid; place-items: center; border-radius: 99px; color: var(--dim); }
  .x:hover { color: var(--text); background: var(--panel); }
  .x:focus-visible { outline: 2px solid var(--accent); }
  @keyframes in { from { opacity: 0; transform: translateY(8px); } }
</style>
