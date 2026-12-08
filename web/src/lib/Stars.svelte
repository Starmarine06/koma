<script lang="ts">
  import Icon from './Icon.svelte'
  // Half-star rating, 0.5 to 5. Read-only when no onchange is given.
  let { value = null, onchange, size = 20 }: { value?: number | null; onchange?: (v: number | null) => void; size?: number } = $props()
  let hover = $state<number | null>(null)
  let box: HTMLElement | undefined = $state()
  const shown = $derived(hover ?? value ?? 0)

  function at(e: MouseEvent): number {
    const r = box!.getBoundingClientRect()
    return Math.min(5, Math.max(0.5, Math.ceil(((e.clientX - r.left) / r.width) * 10) / 2))
  }
  function key(e: KeyboardEvent) {
    if (!onchange) return
    const v = value ?? 0
    if (e.key === 'ArrowRight' || e.key === 'ArrowUp') { e.preventDefault(); onchange(Math.min(5, v + 0.5)) }
    else if (e.key === 'ArrowLeft' || e.key === 'ArrowDown') { e.preventDefault(); onchange(v <= 0.5 ? null : v - 0.5) }
    else if (e.key === 'Backspace' || e.key === 'Delete') { e.preventDefault(); onchange(null) }
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<span class="stars" class:live={!!onchange} bind:this={box} role={onchange ? 'slider' : 'img'} tabindex={onchange ? 0 : -1}
  aria-label="Rating" aria-valuemin="0" aria-valuemax="5" aria-valuenow={value ?? 0} aria-valuetext={value ? `${value} of 5 stars` : 'Not rated'}
  onmousemove={(e) => onchange && (hover = at(e))} onmouseleave={() => (hover = null)}
  onclick={(e) => { if (!onchange) return; const v = at(e); onchange(v === value ? null : v) }} onkeydown={key} style="--n: {size}px">
  {#each [1, 2, 3, 4, 5] as i}
    <span class="s">
      <span class="base"><Icon name="star" size={size} stroke={1.5} /></span>
      <span class="fill" style="width: {Math.max(0, Math.min(1, shown - (i - 1))) * 100}%"><Icon name="star" size={size} stroke={1.5} /></span>
    </span>
  {/each}
</span>

<style>
  .stars { display: inline-flex; gap: 1px; }
  .stars.live { cursor: pointer; }
  .s { position: relative; width: var(--n); height: var(--n); display: block; }
  .base { color: var(--line); position: absolute; inset: 0; }
  .fill { color: var(--accent); position: absolute; inset: 0 auto 0 0; overflow: hidden; }
  .fill :global(svg) { fill: currentColor; }
  .stars.live:hover .fill { color: color-mix(in oklch, var(--accent) 85%, var(--text)); }
</style>
