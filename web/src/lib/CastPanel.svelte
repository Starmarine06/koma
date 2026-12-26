<script lang="ts">
  import { onMount } from 'svelte'
  import { invoke } from '@tauri-apps/api/core'
  import Icon from './Icon.svelte'
  import { clock, errText } from './util'

  interface Device { id: string; name: string; kind: 'chromecast' | 'dlna' }
  interface Status { state: string; position: number; duration: number; error: string | null }

  let { source, duration, onprogress, onclose }: {
    source: () => Promise<unknown>
    duration: number
    onprogress: (at: number) => void
    onclose: (at: number, finished: boolean) => void
  } = $props()

  let devices = $state<Device[]>([])
  let searching = $state(false)
  let starting = $state('')
  let error = $state('')
  let on = $state<string | null>(null) // the screen we are casting to
  let link = $state<{ link: string; qr: string | null } | null>(null)
  let status = $state<Status | null>(null)
  let dragging = $state<number | null>(null)
  let done = false

  const length = $derived(Math.max(status?.duration ?? 0, duration))
  const words: Record<string, string> = { connecting: 'Connecting…', playing: 'Playing', paused: 'Paused', buffering: 'Loading…', ended: 'Finished' }

  async function search() {
    searching = true
    error = ''
    try { devices = await invoke<Device[]>('cast_devices') } catch (e) { error = errText(e) }
    searching = false
  }

  async function start(device: Device | null) {
    starting = device?.id ?? 'link'
    error = ''
    try {
      const out = await invoke<{ link: string | null; qr: string | null }>('cast_start', { device: device?.id ?? null, source: await source() })
      if (done) { await invoke('cast_stop'); return }
      if (out.link) link = { link: out.link, qr: out.qr }
      else on = device!.name
    } catch (e) { error = errText(e) }
    starting = ''
  }

  async function control(action: 'play' | 'pause' | 'seek', value?: number) {
    try { await invoke('cast_control', { action, value: value ?? null }) } catch (e) { error = errText(e) }
  }

  async function stop(finished = false) {
    if (done) return
    done = true
    const at = await invoke<number>('cast_stop').catch(() => 0)
    onclose(on ? at : 0, finished)
  }

  onMount(() => {
    search()
    const poll = setInterval(async () => {
      if (!on) return
      const s = await invoke<Status | null>('cast_status').catch(() => null)
      if (!s || done) return
      status = s
      if (s.state === 'error') error = s.error ?? 'Casting stopped.'
      else {
        error = s.error ?? ''
        if (s.state === 'ended') stop(true)
        else onprogress(s.position)
      }
    }, 1000)
    return () => {
      clearInterval(poll)
      if (!done) { done = true; invoke('cast_stop').catch(() => {}) }
    }
  })
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="cast" onclick={(e) => e.stopPropagation()} ondblclick={(e) => e.stopPropagation()}>
  <div class="box panel">
    <div class="head">
      <Icon name="cast" size={20} />
      <strong>{on ?? (link ? 'Watch in a browser' : 'Play on another screen')}</strong>
      <button class="btn ghost" onclick={() => stop()}>{on || link ? 'Stop' : 'Close'}</button>
    </div>

    {#if on}
      <p class="dim" role="status">{words[status?.state ?? 'connecting'] ?? ''}</p>
      {#if status?.state !== 'error'}
        <div class="seek">
          <span>{clock(dragging ?? status?.position ?? 0)}</span>
          <input type="range" min="0" max={length || 1} step="1" value={dragging ?? status?.position ?? 0} aria-label="Seek"
            oninput={(e) => (dragging = Number(e.currentTarget.value))}
            onchange={(e) => { control('seek', Number(e.currentTarget.value)); dragging = null }} />
          <span>{length ? clock(length) : '--:--'}</span>
        </div>
        <div class="row">
          <button class="btn" onclick={() => control('seek', (status?.position ?? 0) - 10)}>−10 s</button>
          <button class="btn primary" onclick={() => control(status?.state === 'paused' ? 'play' : 'pause')}>{status?.state === 'paused' ? 'Play' : 'Pause'}</button>
          <button class="btn" onclick={() => control('seek', Math.min((status?.position ?? 0) + 30, length ? length - 2 : Infinity))}>+30 s</button>
        </div>
      {/if}
    {:else if link}
      <p class="dim">Scan this with your phone, or type the address into any browser on the same Wi-Fi.</p>
      {#if link.qr}<div class="qr">{@html link.qr}</div>{/if}
      <p class="selectable addr">{link.link}</p>
      <p class="dim small">Keep Koma open. Anyone on your Wi-Fi who has this address can watch this video until you press Stop.</p>
    {:else}
      {#each devices as d (d.id)}
        <button class="device" disabled={!!starting} onclick={() => start(d)}>
          <span>{d.name}</span><small class="dim">{starting === d.id ? 'Connecting…' : d.kind === 'chromecast' ? 'Chromecast' : 'Smart TV'}</small>
        </button>
      {/each}
      {#if searching}<p class="dim">Looking for TVs…</p>
      {:else if !devices.length}<p class="dim">No TVs found. Check the TV is on and on the same Wi-Fi.</p>{/if}
      <button class="device" disabled={!!starting} onclick={() => start(null)}>
        <span>Phone, tablet or another computer</span><small class="dim">{starting === 'link' ? 'Getting ready…' : 'Opens in its browser'}</small>
      </button>
      <button class="btn ghost" disabled={searching} onclick={search}>Search again</button>
      <p class="dim small">If Windows asks, allow Koma on private networks.</p>
    {/if}

    {#if error}<p class="bad" role="alert">{error}</p>{/if}
  </div>
</div>

<style>
  .cast { position: absolute; inset: 0; z-index: 40; display: grid; place-items: center; background: #000d; color: #fff; }
  .box { width: min(440px, 92%); max-height: 90%; overflow: auto; padding: 18px; display: flex; flex-direction: column; gap: 10px; text-align: center; }
  .head { display: flex; align-items: center; gap: 10px; text-align: left; }
  .head strong { flex: 1; }
  .device { display: flex; justify-content: space-between; align-items: center; gap: 12px; padding: 12px; border: 1px solid #ffffff22; border-radius: 10px; background: #ffffff0d; color: inherit; text-align: left; cursor: pointer; }
  .device:hover:not(:disabled), .device:focus-visible { background: #ffffff1f; }
  .seek { display: flex; align-items: center; gap: 8px; }
  .seek input { flex: 1; }
  .row { display: flex; justify-content: center; gap: 8px; }
  .qr :global(svg) { border-radius: 8px; max-width: 220px; height: auto; }
  .addr { word-break: break-all; }
  .small { font-size: 12px; }
  .bad { color: #ff9c9c; }
</style>
