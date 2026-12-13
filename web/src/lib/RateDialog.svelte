<script lang="ts">
  import ScoreInput from './ScoreInput.svelte'
  import { asFormat, scoreText } from './scores'
  import { session } from './session.svelte'
  import { rating, closeRating } from './rating.svelte'
  import { rate } from './session.svelte'
  import { toast } from './toast.svelte'
  import { errText } from './util'

  let score = $state(0)
  const format = $derived(asFormat(session.user?.score_format))
  let saving = $state(false)
  let box: HTMLElement | undefined = $state()
  const m = $derived(rating.wait ? null : rating.media)
  $effect(() => { if (m) { score = 0; box?.focus() } })
  // a fullscreen player covers everything else on the page; the browser's top layer is above it
  const onTop = (node: HTMLElement) => node.showPopover()

  async function save() {
    if (!m || !score) return
    saving = true
    try {
      await rate(m, score)
      toast(`Scored ${m.title} ${scoreText(score, format)} on AniList`, 'ok')
      closeRating()
    } catch (e) {
      toast('Couldn’t save the score: ' + errText(e), 'error')
    } finally {
      saving = false
    }
  }
  function key(e: KeyboardEvent) {
    if (e.key === 'Escape') { e.stopPropagation(); closeRating() }
    else if (e.key === 'Enter' && score && (e.target as HTMLElement).tagName !== 'INPUT') { e.preventDefault(); save() }
  }
</script>

{#if m}
  <div class="veil" popover="manual" use:onTop role="presentation" onmousedown={(e) => e.target === e.currentTarget && closeRating()}>
    <div class="card panel" role="dialog" aria-modal="true" aria-label="Rate {m.title}" tabindex="-1" bind:this={box} onkeydown={key}>
      <small class="dim legend">Finished</small>
      <h2>{m.title}</h2>
      <p class="dim">How was it? This goes onto your AniList.</p>
      <div class="in"><ScoreInput {format} value={score} onchange={(v) => (score = v)} /></div>
      <p class="word">{score ? scoreText(score, format) : 'Pick a score'}</p>
      <div class="acts">
        <button class="btn ghost" onclick={closeRating}>Skip</button>
        <button class="btn primary" disabled={!score || saving} onclick={save}>{saving ? 'Saving…' : 'Save score'}</button>
      </div>
    </div>
  </div>
{/if}

<style>
  .veil { position: fixed; inset: 0; width: 100%; height: 100%; max-width: none; max-height: none; margin: 0; padding: 0; border: 0; color: inherit; display: grid; place-items: center; background: oklch(0 0 0 / 0.55); backdrop-filter: blur(3px); animation: fade 0.15s; }
  .card { width: min(26rem, 92vw); padding: var(--s5); display: grid; gap: var(--s3); text-align: center; justify-items: center; outline: none; animation: rise 0.2s var(--ease); }
  h2 { margin: 0; font-size: 1.25rem; line-height: 1.25; }
  p { margin: 0; }
  .word { font-weight: 600; min-height: 1.4em; }
  .acts { display: flex; gap: var(--s3); margin-top: var(--s2); }
</style>
