<script lang="ts">
  import { profiles, unlockProfile, switchProfile } from './profiles.svelte'
  import { errText } from './util'

  let pin = $state('')
  let error = $state('')
  let busy = $state(false)
  // the profile whose PIN is being asked for: the one in use, unless another was picked
  let picked = $state('')
  const target = $derived(profiles.list.find((p) => p.id === (picked || profiles.active)))

  async function go(e: SubmitEvent) {
    e.preventDefault()
    if (!target || busy) return
    busy = true
    error = ''
    try {
      if (target.id === profiles.active) await unlockProfile(pin)
      else await switchProfile(target.id, pin)
    } catch (err) {
      error = errText(err)
    } finally {
      pin = ''
      busy = false
    }
  }

  async function pick(id: string) {
    picked = id
    pin = ''
    error = ''
    const p = profiles.list.find((x) => x.id === id)
    if (p && !p.has_pin && id !== profiles.active) await switchProfile(id, '').catch((err) => (error = errText(err)))
  }

  // nothing behind the lock can be reached by keyboard
  function focusHere(node: HTMLElement) {
    const app = [...document.body.querySelectorAll<HTMLElement>('nav, main, .titlebar ~ *')].filter((x) => !node.contains(x) && !x.contains(node))
    app.forEach((x) => (x.inert = true))
    node.querySelector('input')?.focus()
    return { destroy: () => app.forEach((x) => (x.inert = false)) }
  }
</script>

{#if profiles.locked}
  <div class="lock" role="dialog" aria-modal="true" aria-label="Profile locked" use:focusHere onkeydown={(e) => e.stopPropagation()} tabindex="-1">
    <form onsubmit={go}>
      <h2>{target?.name}</h2>
      <input class="field" type="password" inputmode="numeric" autocomplete="off" aria-label="PIN" placeholder="PIN" bind:value={pin} />
      <button class="btn primary" disabled={busy || !pin}>{target?.id === profiles.active ? 'Unlock' : 'Switch'}</button>
      {#if error}<p class="err" role="alert">{error}</p>{/if}
      {#if profiles.list.length > 1}
        <div class="others">
          {#each profiles.list as p (p.id)}
            {#if p.id !== target?.id}<button type="button" class="btn ghost" onclick={() => pick(p.id)}>{p.name}</button>{/if}
          {/each}
        </div>
      {/if}
    </form>
  </div>
{/if}

<style>
  .lock { position: fixed; inset: 0; top: 32px; z-index: 1000; display: grid; place-items: center; background: var(--bg, #0e1a1d); }
  form { display: flex; flex-direction: column; gap: 0.75rem; align-items: stretch; width: 16rem; text-align: center; }
  .others { display: flex; flex-wrap: wrap; gap: 0.5rem; justify-content: center; }
</style>
