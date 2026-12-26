<script lang="ts">
  import Icon from './Icon.svelte'
  import { party, createRoom, joinRoom, leave, relayReady } from './party.svelte'
  import type { Beat } from './party'
  import { toast } from './toast.svelte'

  let { hello, offset = $bindable(), elsewhere, onclose }: {
    hello: () => Beat
    offset: number
    /** What the room is watching, when it isn't this episode. */
    elsewhere: string
    onclose: () => void
  } = $props()

  let typed = $state('')

  async function copy() {
    try { await navigator.clipboard.writeText(party.code); toast('Code copied', 'info', 2000) } catch { /* it is on screen */ }
  }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="party panel" onclick={(e) => e.stopPropagation()}>
  <div class="head">
    <Icon name="people" size={18} />
    <strong>Watch together</strong>
    <button class="btn ghost" onclick={onclose}>Close</button>
  </div>
  {#if !relayReady()}
    <p class="dim">Watch together isn't set up in this build yet.</p>
  {:else if party.status === 'off'}
    <p class="dim small">You each play your own copy. Play, pause and seeking stay in step.</p>
    <button class="btn primary" onclick={() => createRoom(hello)}>Start a room</button>
    <form onsubmit={(e) => { e.preventDefault(); joinRoom(typed, hello) }}>
      <input bind:value={typed} placeholder="Friend's code" aria-label="Friend's code" maxlength="14" />
      <button class="btn">Join</button>
    </form>
  {:else}
    <button class="code selectable" onclick={copy} title="Copy">{party.code}</button>
    <p role="status">{party.status === 'joining' ? 'Connecting…' : party.peers > 1 ? `${party.peers} watching` : 'Waiting for your friend. Send them the code.'}</p>
    {#if elsewhere}<p class="warn">They are on {elsewhere}. Open the same episode to sync.</p>{/if}
    <div class="row">
      <span class="dim small">Out of step? My video is</span>
      <button class="btn" onclick={() => (offset -= 0.5)} aria-label="Shift back half a second">−</button>
      <span>{offset > 0 ? '+' : ''}{offset.toFixed(1)} s</span>
      <button class="btn" onclick={() => (offset += 0.5)} aria-label="Shift forward half a second">+</button>
    </div>
    <button class="btn ghost danger" onclick={() => leave()}>Leave room</button>
  {/if}
  {#if party.error}<p class="warn" role="alert">{party.error}</p>{/if}
</div>

<style>
  .party { position: absolute; right: 16px; bottom: 96px; z-index: 30; width: min(320px, 90%); padding: 14px; display: flex; flex-direction: column; gap: 10px; }
  .head { display: flex; align-items: center; gap: 8px; }
  .head strong { flex: 1; }
  form, .row { display: flex; gap: 8px; align-items: center; }
  form input { flex: 1; min-width: 0; text-transform: uppercase; }
  .code { font: 600 24px ui-monospace, monospace; letter-spacing: 3px; background: none; border: 1px dashed #ffffff44; border-radius: 10px; padding: 8px; color: inherit; cursor: pointer; }
  .small { font-size: 12px; }
  .warn { color: #ffcf7a; }
</style>
