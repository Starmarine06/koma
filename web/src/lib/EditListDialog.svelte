<script lang="ts">
  import ScoreInput from './ScoreInput.svelte'
  import { asFormat, scoreText } from './scores'
  import { session, entryFor, saveEntry, rate } from './session.svelte'
  import { editing, closeEditList } from './editlist.svelte'
  import { toast } from './toast.svelte'
  import { errText } from './util'

  const m = $derived(editing.media)
  const format = $derived(asFormat(session.user?.score_format))
  const manga = $derived(m?.kind === 'manga')
  const options = $derived([
    { id: 'CURRENT', label: manga ? 'Reading' : 'Watching' },
    { id: 'PLANNING', label: manga ? 'Plan to read' : 'Plan to watch' },
    { id: 'COMPLETED', label: 'Completed' },
    { id: 'PAUSED', label: 'Paused' },
    { id: 'DROPPED', label: 'Dropped' },
    { id: 'REPEATING', label: manga ? 'Rereading' : 'Rewatching' },
  ])

  let status = $state('PLANNING')
  let progress = $state(0)
  let score = $state(0)
  let had = $state(0)
  let saving = $state(false)
  let box: HTMLElement | undefined = $state()

  $effect(() => {
    if (!m) return
    const e = entryFor(m.id, m.kind)
    status = e?.status ?? 'PLANNING'
    progress = e?.progress ?? 0
    score = had = e?.score ?? 0
    box?.focus()
  })

  const max = $derived(editing.total ?? entryFor(m?.id ?? 0, m?.kind ?? 'anime')?.total ?? null)
  function pickStatus(s: string) {
    status = s
    // finishing a title means all of it is done
    if (s === 'COMPLETED' && max) progress = max
  }
  function setProgress(v: number) {
    progress = Math.max(0, Math.min(max ?? 9999, Math.floor(Number.isFinite(v) ? v : 0)))
  }

  async function save() {
    if (!m) return
    saving = true
    try {
      await saveEntry(m, status, progress, max)
      if (score !== had) await rate(m, score)
      toast(`Saved ${m.title}`, 'ok', 2500)
      closeEditList()
    } catch (e) {
      toast('Couldn’t save: ' + errText(e), 'error')
    } finally {
      saving = false
    }
  }
  function key(e: KeyboardEvent) {
    if (e.key === 'Escape') { e.stopPropagation(); closeEditList() }
    else if (e.key === 'Enter' && (e.target as HTMLElement).tagName === 'INPUT') { e.preventDefault(); save() }
  }
</script>

{#if m}
  <div class="veil" role="presentation" onmousedown={(e) => e.target === e.currentTarget && closeEditList()}>
    <div class="card panel" role="dialog" aria-modal="true" aria-label="Edit list entry for {m.title}" tabindex="-1" bind:this={box} onkeydown={key}>
      <small class="dim legend">Edit list</small>
      <h2>{m.title}</h2>

      <div class="grp">
        <span class="lab" id="el-status">Status</span>
        <div class="chips" role="radiogroup" aria-labelledby="el-status">
          {#each options as o}
            <button class="chip" class:on={status === o.id} role="radio" aria-checked={status === o.id} onclick={() => pickStatus(o.id)}>{o.label}</button>
          {/each}
        </div>
      </div>

      <label class="grp">
        <span class="lab">{manga ? 'Chapters read' : 'Episodes watched'}{max ? ` (of ${max})` : ''}</span>
        <input class="field" type="number" min="0" max={max ?? undefined} value={progress} oninput={(e) => setProgress(e.currentTarget.valueAsNumber)} />
      </label>

      <div class="grp">
        <span class="lab">Score {score ? `· ${scoreText(score, format)}` : '· unrated'}</span>
        <ScoreInput {format} value={score} onchange={(v) => (score = v)} />
      </div>

      <div class="acts">
        <button class="btn ghost" onclick={closeEditList}>Cancel</button>
        <button class="btn primary" disabled={saving} onclick={save}>{saving ? 'Saving…' : 'Save'}</button>
      </div>
    </div>
  </div>
{/if}

<style>
  .veil { position: fixed; inset: 0; z-index: 60; display: grid; place-items: center; background: oklch(0 0 0 / 0.55); backdrop-filter: blur(3px); animation: fade 0.15s; }
  .card { width: min(30rem, 92vw); padding: var(--s5); display: grid; gap: var(--s4); outline: none; animation: rise 0.2s var(--ease); }
  h2 { margin: 0; font-size: 1.25rem; line-height: 1.25; }
  .grp { display: grid; gap: var(--s2); }
  .lab { font-size: 0.8125rem; font-weight: 600; }
  .chips { display: flex; flex-wrap: wrap; gap: var(--s2); }
  .chip { padding: 0.35rem 0.75rem; border-radius: var(--radius, 8px); border: 1px solid var(--line, oklch(1 0 0 / 0.15)); background: transparent; color: inherit; cursor: pointer; font: inherit; }
  .chip.on { background: var(--accent); color: var(--on-accent, #000); border-color: var(--accent); }
  .chip:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
  input[type='number'] { width: 8rem; }
  .acts { display: flex; gap: var(--s3); justify-content: flex-end; margin-top: var(--s2); }
</style>
