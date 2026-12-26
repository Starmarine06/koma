<script lang="ts">
  import { fromRaw, toRaw, FACES, type ScoreFormat } from './scores'
  // Scores the way the AniList account does. value and onchange use AniList's 0 to 100 (0 means no score).
  let { format, value = 0, onchange }: { format: ScoreFormat; value?: number; onchange: (raw: number) => void } = $props()
  const pick = $derived(fromRaw(value, format))
  // the slider moves freely while dragging; the score is saved once, when the thumb is let go
  let draft = $state(0)
  $effect(() => { draft = value })
  const steps = $derived(format === 'POINT_5' ? 5 : format === 'POINT_3' ? 3 : 10)
  const choose = (n: number) => onchange(n === pick ? 0 : toRaw(n, format))
  function commit(e: Event, max: number) {
    const el = e.currentTarget as HTMLInputElement
    if (el.value.trim() === '') return onchange(0)
    const n = Math.min(max, Math.max(0, Number(el.value)))
    if (Number.isFinite(n)) onchange(toRaw(n, format))
  }
  const key = (e: KeyboardEvent) => e.key === 'Enter' && (e.currentTarget as HTMLInputElement).blur()
</script>

{#if format === 'POINT_100'}
  <div class="num">
    <input type="range" min="0" max="100" step="1" value={draft} aria-label="Score out of 100" oninput={(e) => (draft = Number(e.currentTarget.value))} onchange={(e) => onchange(Number(e.currentTarget.value))} />
    <input class="field" type="number" min="0" max="100" step="1" value={value || ''} placeholder="0" aria-label="Score" onchange={(e) => commit(e, 100)} onkeydown={key} /><span class="dim">/ 100</span>
  </div>
{:else if format === 'POINT_10_DECIMAL'}
  <div class="num">
    <input class="field" type="number" min="0" max="10" step="0.1" value={value ? (value / 10).toFixed(1) : ''} placeholder="0.0" aria-label="Score" onchange={(e) => commit(e, 10)} onkeydown={key} /><span class="dim">/ 10</span>
  </div>
{:else}
  <div class="row" role="radiogroup" aria-label="Score">
    {#each Array.from({ length: steps }, (_, i) => i + 1) as n}
      <button class="pip" class:on={pick === n} role="radio" aria-checked={pick === n} onclick={() => choose(n)}
        title={format === 'POINT_3' ? ['Disliked it', 'It was fine', 'Liked it'][n - 1] : format === 'POINT_5' ? `${n} star${n > 1 ? 's' : ''}` : `${n} out of 10`}>
        {format === 'POINT_3' ? FACES[n - 1] : n}
      </button>
    {/each}
  </div>
{/if}

<style>
  .row { display: inline-flex; gap: 5px; flex-wrap: wrap; justify-content: center; }
  .pip { all: unset; box-sizing: border-box; cursor: pointer; min-width: 2.1rem; height: 2.1rem; padding: 0 6px; display: grid; place-items: center; border-radius: var(--radius); border: 1px solid var(--line); background: var(--panel-2); font-weight: 600; font-size: 0.95rem; transition: background 0.12s, border-color 0.12s, transform 0.12s; }
  .pip:hover { border-color: var(--accent); transform: translateY(-1px); }
  .pip:focus-visible { outline: 2px solid var(--accent); }
  .pip.on { background: var(--accent); color: var(--on-accent); border-color: var(--accent); }
  .num { display: inline-flex; align-items: center; gap: var(--s2); }
  .num .field { width: 5rem; text-align: center; }
  input[type='range'] { width: 9rem; accent-color: var(--accent); }
</style>
