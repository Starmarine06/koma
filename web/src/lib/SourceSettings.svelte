<script lang="ts">
  import * as api from './api'
  import Icon from './Icon.svelte'
  import { toast } from './toast.svelte'
  import { errText } from './util'

  let { source, onclose }: { source: api.Installed; onclose: () => void } = $props()

  let prefs = $state<api.Pref[]>([])
  let loading = $state(true)
  let error = $state('')
  let reveal = $state<Record<string, boolean>>({})
  let drafts = $state<Record<string, string>>({})
  let dialog: HTMLDivElement | undefined = $state()

  async function load() {
    try {
      prefs = await api.srcPrefs(source.id)
      drafts = Object.fromEntries(prefs.filter((p) => p.kind === 'text').map((p) => [p.key, String(p.value ?? '')]))
      error = ''
    } catch (e) { error = errText(e) } finally { loading = false }
  }
  $effect(() => { load() })
  $effect(() => { dialog?.focus() })

  async function put(p: api.Pref, value: boolean | string | string[]) {
    try {
      await api.srcPrefSet(source.id, p.key, value)
    } catch (e) { toast(`Couldn’t save that setting: ${errText(e)}`, 'error', 6000) }
    // extensions may change other settings in response, so show what they ended up with
    await load()
  }

  const secret = (p: api.Pref) => /pass|token|secret|api.?key|auth/i.test(p.key + ' ' + p.title)
  const summaryOf = (p: api.Pref) => {
    if (!p.summary) return ''
    if (p.kind === 'list' && p.summary.includes('%s')) {
      const i = p.entry_values.indexOf(String(p.value))
      return p.summary.replace('%s', i >= 0 ? p.entries[i] : String(p.value))
    }
    return p.summary
  }
  const toggleMulti = (p: api.Pref, v: string, on: boolean) => {
    const cur = new Set(p.value as string[])
    if (on) cur.add(v); else cur.delete(v)
    // keep the extension's own ordering
    put(p, p.entry_values.filter((x) => cur.has(x)))
  }
  function onKey(e: KeyboardEvent) { if (e.key === 'Escape') { e.stopPropagation(); onclose() } }
</script>

<svelte:window onkeydown={onKey} />

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="scrim" onclick={(e) => { if (e.target === e.currentTarget) onclose() }}>
  <div class="dlg panel" role="dialog" aria-modal="true" aria-label="{source.name} settings" tabindex="-1" bind:this={dialog}>
    <header>
      <div class="grow"><h2>{source.name}</h2><small class="dim legend">{source.kind} · {source.lang} · v{source.version}</small></div>
      <button class="btn ghost icon" onclick={onclose} aria-label="Close settings"><Icon name="close" /></button>
    </header>
    <div class="body">
      {#if loading}
        <div class="skeleton" style="height: 120px"></div>
      {:else if error}
        <p class="err selectable">{error}</p>
        <button class="btn" onclick={() => { loading = true; load() }}><Icon name="refresh" size={16} /> Try again</button>
      {:else if prefs.length === 0}
        <p class="dim">This source has no settings.</p>
      {:else}
        {#each prefs as p (p.key)}
          <div class="item" class:off={!p.enabled}>
            {#if p.kind === 'switch'}
              <label class="line">
                <span class="grow"><strong>{p.title}</strong>{#if summaryOf(p)}<small class="dim">{summaryOf(p)}</small>{/if}</span>
                <input type="checkbox" role="switch" checked={p.value === true} disabled={!p.enabled} onchange={(e) => put(p, e.currentTarget.checked)} />
              </label>
            {:else if p.kind === 'list'}
              <label class="stack">
                <strong>{p.title}</strong>
                {#if summaryOf(p)}<small class="dim">{summaryOf(p)}</small>{/if}
                <select class="field" disabled={!p.enabled} value={String(p.value)} onchange={(e) => put(p, e.currentTarget.value)}>
                  {#each p.entries as name, i}<option value={p.entry_values[i]}>{name}</option>{/each}
                </select>
              </label>
            {:else if p.kind === 'text'}
              <div class="stack">
                <label for="p-{p.key}"><strong>{p.title}</strong></label>
                {#if summaryOf(p)}<small class="dim selectable">{summaryOf(p)}</small>{/if}
                <div class="add">
                  <input id="p-{p.key}" class="field grow" type={secret(p) && !reveal[p.key] ? 'password' : 'text'} disabled={!p.enabled}
                    autocomplete="off" spellcheck="false" bind:value={drafts[p.key]}
                    onkeydown={(e) => { if (e.key === 'Enter') put(p, drafts[p.key] ?? '') }}
                    onblur={() => { if ((drafts[p.key] ?? '') !== String(p.value ?? '')) put(p, drafts[p.key] ?? '') }} />
                  {#if secret(p)}
                    <button class="btn icon" onclick={() => (reveal[p.key] = !reveal[p.key])} aria-label={reveal[p.key] ? 'Hide' : 'Show'} aria-pressed={!!reveal[p.key]}><Icon name="eye" size={16} /></button>
                  {/if}
                </div>
              </div>
            {:else}
              <fieldset class="stack">
                <legend><strong>{p.title}</strong></legend>
                {#if summaryOf(p)}<small class="dim">{summaryOf(p)}</small>{/if}
                {#each p.entries as name, i}
                  <label class="check"><input type="checkbox" disabled={!p.enabled} checked={(p.value as string[]).includes(p.entry_values[i])} onchange={(e) => toggleMulti(p, p.entry_values[i], e.currentTarget.checked)} /> {name}</label>
                {/each}
              </fieldset>
            {/if}
          </div>
        {/each}
      {/if}
    </div>
    <footer><small class="dim">Settings are saved on this computer and apply straight away.</small></footer>
  </div>
</div>

<style>
  .scrim { position: fixed; inset: 0; z-index: 70; background: oklch(0 0 0 / 0.55); display: grid; place-items: center; padding: var(--s5); }
  .dlg { width: min(560px, 100%); max-height: min(720px, 100%); display: flex; flex-direction: column; box-shadow: var(--shadow); outline: none; }
  header { display: flex; align-items: center; gap: var(--s3); padding: var(--s4) var(--s4) var(--s3); border-bottom: 1px solid var(--line); }
  h2 { font-size: 1.1rem; }
  .grow { flex: 1; min-width: 0; display: grid; }
  .body { padding: var(--s3) var(--s4); overflow-y: auto; display: grid; gap: var(--s3); }
  footer { padding: var(--s3) var(--s4); border-top: 1px solid var(--line); }
  .item { padding-bottom: var(--s3); border-bottom: 1px solid var(--line); }
  .item:last-child { border-bottom: 0; }
  .item.off { opacity: 0.55; }
  .line { display: flex; align-items: center; gap: var(--s3); cursor: pointer; }
  .line .grow, .stack { display: grid; gap: var(--s1); }
  .stack { border: 0; padding: 0; min-width: 0; }
  small { font-size: 0.82rem; overflow-wrap: anywhere; }
  .add { display: flex; gap: var(--s2); }
  .check { display: flex; align-items: center; gap: var(--s2); padding: var(--s1) 0; cursor: pointer; }
  input[type='checkbox'] { accent-color: var(--accent); width: 1.05rem; height: 1.05rem; }
</style>
