<script lang="ts">
  import { cubicOut } from 'svelte/easing'
  import { tip, hideTip } from './tipstate.svelte'
  const W = 270
  let box: HTMLElement | undefined = $state()
  // to the right of the card when there is room, else to its left; kept inside the window vertically
  const right = $derived(tip.x + tip.w + 10 + W < window.innerWidth)
  const left = $derived(right ? tip.x + tip.w + 10 : Math.max(8, tip.x - W - 10))
  const top = $derived(Math.max(48, Math.min(tip.y, window.innerHeight - (box?.offsetHeight ?? 240) - 8)))

  const still = () => window.matchMedia('(prefers-reduced-motion: reduce)').matches
  /** Grows out of the card's edge and fades; only transform and opacity change, so it stays smooth. */
  function pop(_: Element, { dir, out = false }: { dir: number; out?: boolean }) {
    return {
      duration: still() ? 0 : out ? 110 : 220,
      easing: cubicOut,
      css: (t: number, u: number) => `opacity: ${t}; transform: translateX(${dir * 14 * u}px) scale(${0.94 + 0.06 * t});`,
    }
  }
</script>

<!-- any press, wheel or key (and a page change under the pointer) ends the hover card at once -->
<svelte:window onpointerdowncapture={hideTip} onwheel={hideTip} onkeydowncapture={hideTip} onblur={hideTip} />

{#if tip.open && tip.data}
  {@const d = tip.data}
  <div class="tip" id="koma-tip" bind:this={box} role="tooltip"style="left: {left}px; top: {top}px; width: {W}px; transform-origin: {right ? 'left' : 'right'} 24px"
    in:pop={{ dir: right ? -1 : 1 }} out:pop={{ dir: right ? -1 : 1, out: true }}>
    <div class="head" style="--i: 0">
      <b class="t">{d.title}</b>
      {#if d.match}<span class="m legend">{d.match}% match</span>{/if}
    </div>
    {#if d.facts.length}
      <div class="facts">
        {#each d.facts as [k, v], i}<div class="f" style="--i: {i + 1}"><span class="k">{k}</span><span class="v">{v}</span></div>{/each}
      </div>
    {/if}
    {#if d.genres?.length}<div class="g" style="--i: {d.facts.length + 1}">{#each d.genres as g}<span class="chip">{g}</span>{/each}</div>{/if}
    {#if d.note}<p class="n" style="--i: {d.facts.length + 2}">{d.note}</p>{/if}
  </div>
{/if}

<style>
  .tip {
    position: fixed; z-index: 90; pointer-events: none; display: grid; gap: var(--s3); padding: var(--s3) var(--s4); border-radius: var(--card);
    background: var(--panel-2); box-shadow: 0 18px 44px oklch(0 0 0 / 0.55), 0 0 0 1px var(--line); will-change: transform, opacity;
  }
  .head { display: grid; gap: 2px; }
  .t { font-size: 0.95rem; line-height: 1.25; }
  .m { color: var(--accent); font-size: 0.75rem; }
  .facts { display: grid; gap: 3px; font-size: 0.82rem; }
  .f { display: flex; justify-content: space-between; gap: var(--s3); }
  .k { color: var(--dim); }
  .v { text-align: right; }
  .g { display: flex; flex-wrap: wrap; gap: 4px; }
  .g .chip { cursor: default; font-size: 0.72rem; }
  .n { margin: 0; font-size: 0.8rem; color: var(--dim); line-height: 1.35; }
  /* the contents arrive one after another */
  .head, .f, .g, .n { animation: rise 0.26s var(--ease) backwards; animation-delay: calc(60ms + var(--i, 0) * 32ms); }
  @keyframes rise { from { opacity: 0; transform: translateY(5px); } }
  @media (prefers-reduced-motion: reduce) { .head, .f, .g, .n { animation: none; } }
</style>
