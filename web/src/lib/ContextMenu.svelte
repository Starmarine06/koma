<script lang="ts">
  import { tick } from 'svelte'
  import { ctx, closeMenu, showMenu, type MenuItem } from './ctxmenu.svelte'
  import { back, ahead, canBack, canAhead, search, go } from './nav.svelte'
  import { prefs, save } from './theme.svelte'
  import { toast } from './toast.svelte'

  let box: HTMLElement | undefined = $state()
  let pos = $state({ x: 0, y: 0 })

  const player = (id: string) => () => window.dispatchEvent(new CustomEvent('koma-player', { detail: id }))
  const selected = () => (window.getSelection()?.toString() ?? '').trim()
  const copyText = (t: string) => navigator.clipboard.writeText(t).catch(() => toast('Couldn’t copy.', 'error'))

  /** What the pointer is over decides the menu. Cards add theirs first, so this only sees the rest. */
  function onContext(e: MouseEvent) {
    if (e.defaultPrevented) return
    const t = e.target as HTMLElement
    const field = t.closest('input, textarea') as HTMLInputElement | HTMLTextAreaElement | null
    const items: MenuItem[] = []
    if (field && !(field instanceof HTMLInputElement && ['range', 'checkbox', 'radio', 'button'].includes(field.type))) {
      const has = (field.selectionEnd ?? 0) > (field.selectionStart ?? 0)
      const ro = field.readOnly || field.disabled
      field.focus()
      items.push(
        { label: 'Cut', hint: 'Ctrl+X', disabled: !has || ro, run: () => document.execCommand('cut') },
        { label: 'Copy', hint: 'Ctrl+C', disabled: !has, run: () => document.execCommand('copy') },
        { label: 'Paste', hint: 'Ctrl+V', disabled: ro, run: () => navigator.clipboard.readText().then((s) => document.execCommand('insertText', false, s)).catch(() => toast('Press Ctrl+V to paste.', 'info')) },
        'sep',
        { label: 'Select all', hint: 'Ctrl+A', run: () => field.select() },
      )
      return showMenu(e, items)
    }
    const sel = selected()
    if (sel) {
      items.push({ label: 'Copy', hint: 'Ctrl+C', run: () => copyText(sel) }, 'sep')
    } else if (t.closest('.selectable')) {
      const text = (t.closest('.selectable') as HTMLElement).innerText.trim()
      if (text) items.push({ label: 'Copy text', run: () => copyText(text) }, 'sep')
    }
    if (t.closest('[aria-label="Player"]')) {
      items.push(
        { label: 'Play or pause', hint: 'Space', run: player('p-toggle') },
        { label: 'Skip opening or ending', run: player('p-skip-intro') },
        { label: 'Back 10 seconds', run: player('p-skip-back') },
        { label: 'Forward 10 seconds', run: player('p-skip-fwd') },
        'sep',
        { label: 'Mute or unmute', hint: 'M', run: player('p-mute') },
        { label: 'Subtitles on or off', run: player('p-subs') },
        { label: 'Slower', run: player('p-speed-down') },
        { label: 'Faster', run: player('p-speed-up') },
        'sep',
        { label: 'Episodes', run: player('p-episodes') },
        { label: 'Picture in picture', run: player('p-pip') },
        { label: 'Screenshot', run: player('p-shot') },
        { label: 'Full screen', hint: 'F', run: player('p-fullscreen') },
        'sep',
        { label: 'Close player', hint: 'Esc', run: player('p-close') },
      )
      return showMenu(e, items)
    }
    items.push(
      { label: 'Back', hint: 'Alt+Left', disabled: !canBack(), run: back },
      { label: 'Forward', hint: 'Alt+Right', disabled: !canAhead(), run: ahead },
      'sep',
      { label: 'Search', hint: 'Ctrl+K', run: () => search() },
      { label: 'Home', run: () => go('home') },
      { label: 'Chart', run: () => go('chart') },
      { label: 'Settings', run: () => go('settings') },
      'sep',
      { label: prefs.sidebar === 'full' ? 'Narrow the sidebar' : 'Widen the sidebar', hint: 'Ctrl+B', run: () => { prefs.sidebar = prefs.sidebar === 'full' ? 'compact' : 'full'; save() } },
    )
    showMenu(e, items)
  }

  // keep the menu on screen
  $effect(() => {
    if (!ctx.open) return
    const { x, y } = ctx
    pos = { x, y }
    tick().then(() => {
      if (!box) return
      const r = box.getBoundingClientRect()
      pos = { x: Math.max(6, Math.min(x, window.innerWidth - r.width - 6)), y: Math.max(6, Math.min(y, window.innerHeight - r.height - 6)) }
      box.querySelector<HTMLButtonElement>('button:not(:disabled)')?.focus()
    })
  })

  function key(e: KeyboardEvent) {
    if (!ctx.open) return
    if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); closeMenu(); return }
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault(); e.stopPropagation()
      const b = [...(box?.querySelectorAll<HTMLButtonElement>('button:not(:disabled)') ?? [])]
      if (!b.length) return
      const i = b.indexOf(document.activeElement as HTMLButtonElement)
      b[(i + (e.key === 'ArrowDown' ? 1 : -1) + b.length) % b.length].focus()
    } else if (e.key === 'Tab') closeMenu()
  }
  const pick = (it: Exclude<MenuItem, 'sep'>) => { closeMenu(); queueMicrotask(it.run) }
</script>

<!-- capture the key before the player and the app see it while the menu is open -->
<svelte:window oncontextmenu={onContext} onkeydowncapture={key} onblur={closeMenu} onresize={closeMenu} onwheel={() => ctx.open && closeMenu()} />

{#if ctx.open}
  <div class="veil" role="presentation" onmousedown={closeMenu} oncontextmenu={(e) => { e.preventDefault(); closeMenu() }}></div>
  <div class="menu panel" role="menu" tabindex="-1" bind:this={box} style="left: {pos.x}px; top: {pos.y}px" onmousedown={(e) => e.preventDefault()}>
    {#each ctx.items as it}
      {#if it === 'sep'}
        <hr />
      {:else}
        <button role="menuitem" disabled={it.disabled} onclick={() => pick(it)}><span>{it.label}</span>{#if it.hint}<small class="dim">{it.hint}</small>{/if}</button>
      {/if}
    {/each}
  </div>
{/if}

<style>
  .veil { position: fixed; inset: 0; z-index: 90; }
  .menu { position: fixed; z-index: 91; min-width: 12.5rem; max-width: 20rem; padding: 5px; display: grid; gap: 1px; box-shadow: 0 18px 48px oklch(0 0 0 / 0.55); border: 1px solid var(--line); animation: pop 0.1s var(--ease); }
  button { all: unset; box-sizing: border-box; display: flex; justify-content: space-between; gap: var(--s4); align-items: center; padding: 7px 10px; border-radius: calc(var(--radius) - 3px); font-size: 0.88rem; cursor: pointer; color: var(--text); }
  button:hover:not(:disabled), button:focus-visible { background: color-mix(in oklch, var(--accent) 22%, var(--panel-2)); }
  button:focus-visible { outline: none; }
  button:disabled { opacity: 0.4; cursor: default; }
  small { font-size: 0.72rem; }
  hr { border: 0; border-top: 1px solid var(--line); margin: 3px 4px; }
  @keyframes pop { from { opacity: 0; transform: scale(0.97); } }
</style>
