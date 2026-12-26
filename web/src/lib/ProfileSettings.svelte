<script lang="ts">
  import { profiles, createProfile, updateProfile, deleteProfile, switchProfile } from './profiles.svelte'
  import { askConfirm } from './confirm.svelte'
  import { toast } from './toast.svelte'
  import { errText } from './util'

  let name = $state('')
  let pin = $state('')
  // the row being worked on, what is being done to it, and what was typed
  let open = $state<{ id: string; what: 'switch' | 'pin' | 'delete' } | null>(null)
  let current = $state('')
  let next = $state('')

  const tell = (e: unknown) => toast(errText(e), 'error', 5000)

  async function add() {
    try { await createProfile(name, pin); name = ''; pin = '' } catch (e) { tell(e) }
  }

  function start(id: string, what: 'switch' | 'pin' | 'delete', hasPin: boolean) {
    current = ''
    next = ''
    open = { id, what }
    if (what !== 'pin' && !hasPin) finish()
  }

  async function finish() {
    if (!open) return
    const { id, what } = open
    try {
      if (what === 'switch') await switchProfile(id, current)
      else if (what === 'pin') { await updateProfile(id, current, { newPin: next }); toast(next ? 'PIN set' : 'PIN removed', 'ok', 3000) }
      else {
        const who = profiles.list.find((p) => p.id === id)?.name
        if (!(await askConfirm(`Delete the profile "${who}"? Its history, settings, sign-in and downloads go with it, for good.`))) { open = null; return }
        await deleteProfile(id, current)
      }
      open = null
    } catch (e) { tell(e) }
  }
</script>

<h3>Profiles</h3>
<p class="dim small">Each profile has its own AniList sign-in, history, settings, sources and downloads. Android extensions are set up separately in each one. A PIN stops others opening it in Koma. It doesn't encrypt the files on your PC.</p>
{#each profiles.list as p (p.id)}
  <div class="panel card">
    <div class="grow"><strong>{p.name}</strong><small class="dim">{p.id === profiles.active ? 'In use' : p.has_pin ? 'PIN locked' : ''}</small></div>
    {#if p.id !== profiles.active}<button class="btn" onclick={() => start(p.id, 'switch', p.has_pin)}>Switch</button>{/if}
    <button class="btn ghost" onclick={() => start(p.id, 'pin', p.has_pin)}>{p.has_pin ? 'Change PIN' : 'Set PIN'}</button>
    {#if p.id !== 'default' && p.id !== profiles.active}<button class="btn ghost danger" onclick={() => start(p.id, 'delete', p.has_pin)}>Delete</button>{/if}
  </div>
  {#if open?.id === p.id}
    <form class="row" onsubmit={(e) => { e.preventDefault(); finish() }}>
      {#if p.has_pin}<input class="field" type="password" inputmode="numeric" autocomplete="off" aria-label="Current PIN" placeholder="Current PIN" bind:value={current} />{/if}
      {#if open.what === 'pin'}<input class="field" type="password" inputmode="numeric" autocomplete="off" aria-label="New PIN" placeholder={p.has_pin ? 'New PIN (empty removes it)' : 'New PIN, 4 digits or more'} bind:value={next} />{/if}
      <button class="btn primary">OK</button>
      <button type="button" class="btn ghost" onclick={() => (open = null)}>Cancel</button>
    </form>
  {/if}
{/each}
<form class="row" onsubmit={(e) => { e.preventDefault(); add() }}>
  <input class="field" aria-label="New profile name" placeholder="New profile name" bind:value={name} />
  <input class="field" type="password" inputmode="numeric" autocomplete="off" aria-label="PIN, optional" placeholder="PIN (optional)" bind:value={pin} />
  <button class="btn" disabled={!name.trim()}>Add profile</button>
</form>

<style>
  .panel { display: flex; align-items: center; gap: 0.5rem; margin-bottom: 0.5rem; padding: 0.75rem; }
  .grow { flex: 1; display: flex; flex-direction: column; }
  .row { display: flex; flex-wrap: wrap; gap: 0.5rem; margin-bottom: 0.75rem; }
</style>
