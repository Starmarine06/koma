<script lang="ts">
  import { playerPrefs, savePlayerPrefs, playerDefaults, SUB_FONTS, sanitizePlayer } from './playerstate.svelte'
  import { SUB_LANGS } from './subs'
  import Icon from './Icon.svelte'
  import { toast } from './toast.svelte'

  const set = <K extends keyof typeof playerPrefs>(k: K, v: (typeof playerPrefs)[K]) => { playerPrefs[k] = v; savePlayerPrefs() }
  const colors = ['#ffffff', '#ffe066', '#7ee8fa', '#9dff9d', '#ff9ec7', '#ffb86b']
  const picture = $derived(`brightness(${playerPrefs.brightness}%) contrast(${playerPrefs.contrast}%) saturate(${playerPrefs.saturation}%)`)

  function resetAll() {
    const keep = { volume: playerPrefs.volume, muted: playerPrefs.muted }
    Object.assign(playerPrefs, playerDefaults, keep)
    savePlayerPrefs()
  }
  async function copy() {
    try { await navigator.clipboard.writeText(JSON.stringify($state.snapshot(playerPrefs))); toast('Player settings copied.', 'info') } catch { toast('Couldn’t copy.', 'error') }
  }
  let pasting = $state(false)
  let pasted = $state('')
  function importIt() {
    try { Object.assign(playerPrefs, sanitizePlayer(JSON.parse(pasted))); savePlayerPrefs(); pasting = false; pasted = ''; toast('Player settings applied.', 'info') }
    catch { toast('That isn’t player settings text.', 'error') }
  }
</script>

<div class="two">
  <div class="col">
    <section>
      <h3>Subtitle look</h3>
      <div class="row"><span>Font</span>
        <div class="seg">{#each [['sans', 'Sans'], ['serif', 'Serif'], ['mono', 'Mono'], ['casual', 'Casual']] as [v, l]}<button class:on={playerPrefs.subFont === v} onclick={() => set('subFont', v as 'sans')}>{l}</button>{/each}</div>
      </div>
      <div class="row"><span>Weight</span>
        <div class="seg">{#each [[400, 'Light'], [600, 'Medium'], [800, 'Bold']] as [v, l]}<button class:on={playerPrefs.subWeight === v} onclick={() => set('subWeight', v as 600)}>{l}</button>{/each}</div>
      </div>
      <div class="row"><span>Colour</span>
        <div class="sw">{#each colors as c}<button class="swatch" class:on={playerPrefs.subColor === c} style="background: {c}" aria-label="Colour {c}" onclick={() => set('subColor', c)}></button>{/each}
          <input type="color" value={playerPrefs.subColor} aria-label="Custom colour" oninput={(e) => set('subColor', e.currentTarget.value)} /></div>
      </div>
      <div class="row"><span>Edge</span>
        <div class="seg">{#each [['none', 'Plain'], ['shadow', 'Outline'], ['box', 'Box']] as [v, l]}<button class:on={playerPrefs.subBg === v} onclick={() => set('subBg', v as 'none')}>{l}</button>{/each}</div>
      </div>
      {#if playerPrefs.subBg === 'box'}
        <label class="row"><span>Box darkness</span><input type="range" min="0" max="100" value={playerPrefs.subBoxOpacity} oninput={(e) => set('subBoxOpacity', +e.currentTarget.value)} /><b class="legend">{playerPrefs.subBoxOpacity}%</b></label>
      {/if}
      <label class="row"><span>Size</span><input type="range" min="60" max="220" step="10" value={playerPrefs.subSize} oninput={(e) => set('subSize', +e.currentTarget.value)} /><b class="legend">{playerPrefs.subSize}%</b></label>
      <label class="row"><span>Height</span><input type="range" min="0" max="35" value={playerPrefs.subLift} oninput={(e) => set('subLift', +e.currentTarget.value)} /><b class="legend">{playerPrefs.subLift}%</b></label>
    </section>

    <section>
      <h3>Loudness</h3>
      <div class="seg">{#each [[1, '100%'], [1.5, '150%'], [2, '200%']] as [v, l]}<button class:on={playerPrefs.boost === v} onclick={() => set('boost', v as 1)}>{l}</button>{/each}</div>
    </section>

    <section>
      <h3>Picture</h3>
      <label class="row"><span>Brightness</span><input type="range" min="50" max="150" step="5" value={playerPrefs.brightness} oninput={(e) => set('brightness', +e.currentTarget.value)} /><b class="legend">{playerPrefs.brightness}%</b></label>
      <label class="row"><span>Contrast</span><input type="range" min="50" max="150" step="5" value={playerPrefs.contrast} oninput={(e) => set('contrast', +e.currentTarget.value)} /><b class="legend">{playerPrefs.contrast}%</b></label>
      <label class="row"><span>Colour</span><input type="range" min="0" max="200" step="10" value={playerPrefs.saturation} oninput={(e) => set('saturation', +e.currentTarget.value)} /><b class="legend">{playerPrefs.saturation}%</b></label>
      <div class="row"><span>Fit</span>
        <div class="seg"><button class:on={playerPrefs.fit === 'contain'} onclick={() => set('fit', 'contain')}>Fit</button><button class:on={playerPrefs.fit === 'cover'} onclick={() => set('fit', 'cover')}>Fill</button></div>
      </div>
    </section>

    <section>
      <h3>Controls</h3>
      <div class="row"><span>Skip buttons and J / L</span>
        <div class="seg">{#each [5, 10, 15, 30, 60] as n}<button class:on={playerPrefs.skipSeconds === n} onclick={() => set('skipSeconds', n as 10)}>{n} s</button>{/each}</div>
      </div>
      <div class="row"><span>Arrow keys</span>
        <div class="seg">{#each [2, 5, 10, 15] as n}<button class:on={playerPrefs.arrowSeconds === n} onclick={() => set('arrowSeconds', n as 5)}>{n} s</button>{/each}</div>
      </div>
      <label class="row"><span>Hide controls after</span><input type="range" min="1" max="10" step="0.5" value={playerPrefs.hideDelay} oninput={(e) => set('hideDelay', +e.currentTarget.value)} /><b class="legend">{playerPrefs.hideDelay} s</b></label>
      <div class="row"><span>Double-click the picture</span>
        <div class="seg">{#each [['fullscreen', 'Full screen'], ['play', 'Play / pause'], ['none', 'Nothing']] as [v, l]}<button class:on={playerPrefs.dblClick === v} onclick={() => set('dblClick', v as 'none')}>{l}</button>{/each}</div>
      </div>
      <div class="row"><span>Mouse wheel</span>
        <div class="seg">{#each [['volume', 'Volume'], ['seek', 'Seek'], ['none', 'Nothing']] as [v, l]}<button class:on={playerPrefs.wheel === v} onclick={() => set('wheel', v as 'none')}>{l}</button>{/each}</div>
      </div>
      <div class="row"><span>Time display</span>
        <div class="seg">{#each [['both', 'Both'], ['elapsed', 'Elapsed'], ['remaining', 'Remaining']] as [v, l]}<button class:on={playerPrefs.timeMode === v} onclick={() => set('timeMode', v as 'both')}>{l}</button>{/each}</div>
      </div>
      <label class="row"><span>Go full screen when playback starts</span><input type="checkbox" checked={playerPrefs.autoFullscreen} onchange={(e) => set('autoFullscreen', e.currentTarget.checked)} /></label>
      <div class="row"><span>Default speed</span>
        <div class="seg">{#each [0.75, 1, 1.25, 1.5, 2] as n}<button class:on={playerPrefs.speed === n} onclick={() => set('speed', n)}>{n}×</button>{/each}</div>
      </div>
    </section>

    <div class="acts">
      <button class="btn" onclick={resetAll}><Icon name="refresh" size={16} /> Reset player</button>
      <button class="btn" onclick={copy}>Copy settings</button>
      <button class="btn" onclick={() => (pasting = !pasting)}>Paste settings…</button>
    </div>
    {#if pasting}
      <div class="paste"><textarea class="field" rows="3" bind:value={pasted} placeholder="Paste player settings here"></textarea><button class="btn primary" onclick={importIt}>Apply</button></div>
    {/if}
  </div>

  <div class="prev panel">
    <h3>Preview</h3>
    <div class="screen" style:filter={picture} style:object-fit={playerPrefs.fit}>
      <div class="scene"></div>
      <p class="sub" data-bg={playerPrefs.subBg} style="font-family: {SUB_FONTS[playerPrefs.subFont]}; color: {playerPrefs.subColor}; font-weight: {playerPrefs.subWeight}; font-size: {0.95 * playerPrefs.subSize / 100}rem; bottom: {playerPrefs.subLift + 14}%; --box: oklch(0 0 0 / {playerPrefs.subBoxOpacity / 100})">Not every story ends the way you wish it would.</p>
      <div class="bar"><span class="fill"></span></div>
      <div class="ctl"><Icon name="play" size={14} /><span>12:41{playerPrefs.timeMode === 'remaining' ? '' : ' / 24:00'}{playerPrefs.timeMode === 'remaining' ? ' −11:19' : ''}</span></div>
    </div>
    <p class="dim small">Changes apply to the player straight away. Brightness, contrast and colour affect the picture only, never the subtitles.</p>
  </div>
</div>

<style>
  .two { display: grid; grid-template-columns: minmax(0, 1fr) 340px; gap: var(--s6); align-items: start; }
  .col { display: grid; gap: var(--s5); min-width: 0; }
  section { display: grid; gap: var(--s3); }
  h3 { font-size: 0.8rem; color: var(--dim); }
  .row { display: flex; align-items: center; gap: var(--s4); justify-content: space-between; flex-wrap: wrap; }
  .row input[type='range'] { flex: none; width: 280px; }
  .sw { display: flex; gap: var(--s2); align-items: center; }
  .swatch { width: 1.6rem; height: 1.6rem; border-radius: 50%; border: 2px solid transparent; cursor: pointer; }
  .swatch.on { border-color: var(--text); outline: 2px solid var(--accent); }
  input[type='color'] { width: 2rem; height: 1.8rem; padding: 0; border: 0; background: none; cursor: pointer; }
  .acts { display: flex; gap: var(--s3); flex-wrap: wrap; }
  .paste { display: grid; gap: var(--s2); }
  .prev { padding: var(--s4); position: sticky; top: var(--s4); display: grid; gap: var(--s3); }
  .screen { position: relative; aspect-ratio: 16 / 9; border-radius: var(--radius); overflow: hidden; background: #000; }
  .scene { position: absolute; inset: 0; background: radial-gradient(circle at 30% 35%, oklch(0.75 0.09 70), transparent 45%), linear-gradient(160deg, oklch(0.45 0.08 250), oklch(0.25 0.06 300)); }
  .sub { position: absolute; left: 6%; right: 6%; margin: 0; text-align: center; line-height: 1.3; }
  .sub[data-bg='shadow'] { text-shadow: 0 0 2px #000, 0 0 4px #000, 1px 1px 3px #000, -1px -1px 3px #000; }
  .sub[data-bg='box'] { background: var(--box); border-radius: 4px; width: fit-content; margin-inline: auto; padding: 0.05em 0.4em; }
  .bar { position: absolute; left: 4%; right: 4%; bottom: 14%; height: 3px; background: oklch(1 0 0 / 0.3); border-radius: 2px; }
  .fill { display: block; width: 52%; height: 100%; background: var(--accent); border-radius: 2px; }
  .ctl { position: absolute; left: 4%; bottom: 3%; display: flex; gap: 8px; align-items: center; color: #fff; font-size: 0.72rem; }
  @media (max-width: 900px) { .two { grid-template-columns: 1fr; } }
</style>
