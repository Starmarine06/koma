<script lang="ts">
  import { ACTIONS, keysOf, isCustom, setKeys, resetAction, resetAll, owner, combo, pretty, type Action } from './keys.svelte'
  import { toast } from './toast.svelte'

  let filter = $state('')
  let capturing = $state<string | null>(null)
  let sure = $state(false)

  const groups = $derived.by(() => {
    const f = filter.trim().toLowerCase()
    const m = new Map<string, Action[]>()
    for (const a of ACTIONS) {
      if (f && !(a.label.toLowerCase().includes(f) || a.group.toLowerCase().includes(f) || keysOf(a.id).some((k) => pretty(k).toLowerCase().includes(f)))) continue
      if (!m.has(a.group)) m.set(a.group, [])
      m.get(a.group)!.push(a)
    }
    return [...m]
  })

  function onCapture(e: KeyboardEvent) {
    if (!capturing) return
    e.preventDefault(); e.stopPropagation()
    if (e.key === 'Escape' && !e.ctrlKey && !e.altKey && !e.shiftKey) { capturing = null; return }
    const c = combo(e)
    if (!c) return
    const a = ACTIONS.find((x) => x.id === capturing)!
    const other = owner(a.scope, c, a.id)
    if (other) {
      setKeys(other.id, keysOf(other.id).filter((k) => k !== c))
      toast(`${pretty(c)} moved here from “${other.label}”.`, 'info', 4000)
    }
    const have = keysOf(a.id)
    if (!have.includes(c)) setKeys(a.id, [...have, c])
    capturing = null
  }
</script>

<svelte:window onkeydowncapture={onCapture} />

<section class="panel">
  <h3>Keyboard shortcuts</h3>
  <p class="dim small">Every action can have any number of keys. Press “Add key”, then the key or combination you want. Esc cancels. A key that’s already used for another action in the same place moves over to the new one.</p>
  <div class="bar">
    <input class="field" placeholder="Find an action or key" aria-label="Find an action or key" bind:value={filter} />
    <button class="btn ghost" onclick={() => { if (sure) { resetAll(); sure = false } else { sure = true; setTimeout(() => (sure = false), 3000) } }}>{sure ? 'Click again to confirm' : 'Reset all'}</button>
  </div>
  {#each groups as [name, list]}
    <h4>{name}</h4>
    <ul>
      {#each list as a (a.id)}
        <li>
          <span class="l">{a.label}</span>
          <span class="k">
            {#each keysOf(a.id) as k}
              <button class="chip" title="Remove this key" onclick={() => setKeys(a.id, keysOf(a.id).filter((x) => x !== k))}>{pretty(k)} <i>×</i></button>
            {/each}
            {#if keysOf(a.id).length === 0}<em class="dim">none</em>{/if}
            <button class="chip add" class:on={capturing === a.id} onclick={() => (capturing = capturing === a.id ? null : a.id)}>{capturing === a.id ? 'Press a key…' : '+ Add key'}</button>
            {#if isCustom(a.id)}<button class="chip rst" onclick={() => resetAction(a.id)}>Reset</button>{/if}
          </span>
        </li>
      {/each}
    </ul>
  {/each}
  {#if groups.length === 0}<p class="dim">No action matches that.</p>{/if}
</section>

<style>
  section { padding: var(--s4); display: grid; gap: var(--s2); }
  h3, h4 { margin: 0; }
  h4 { margin-top: var(--s3); font-family: var(--font-legend); color: var(--dim); letter-spacing: 0.05em; font-size: 0.8rem; text-transform: uppercase; }
  .bar { display: flex; gap: var(--s3); margin: var(--s2) 0; }
  .bar .field { flex: 1; }
  ul { list-style: none; margin: 0; padding: 0; display: grid; }
  li { display: grid; grid-template-columns: minmax(12rem, 1fr) 2fr; gap: var(--s3); align-items: center; padding: 6px 0; border-bottom: 1px solid var(--line); }
  .l { font-size: 0.92rem; }
  .k { display: flex; flex-wrap: wrap; gap: 6px; align-items: center; }
  .chip { all: unset; cursor: pointer; font-family: var(--font-legend); font-size: 0.78rem; padding: 3px 9px; border-radius: 99px; background: var(--panel-2); border: 1px solid var(--line); }
  .chip:hover { border-color: var(--accent); }
  .chip i { font-style: normal; opacity: 0.55; margin-left: 4px; }
  .chip.add { color: var(--dim); border-style: dashed; }
  .chip.add.on { color: var(--accent); border-color: var(--accent); }
  .chip.rst { color: var(--dim); }
</style>
