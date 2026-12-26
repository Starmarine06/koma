<script lang="ts">
  import { img } from './api'
  import Icon from './Icon.svelte'
  import { behavior } from './behavior.svelte'
  import { showMenu, type MenuItem } from './ctxmenu.svelte'
  import { showTip, hideTip, mediaTip, type Tip } from './tipstate.svelte'
  import { cards } from './behavior.svelte'
  import { info, watchCard, statusBadge } from './cardinfo.svelte'
  import { entryFor, addToList } from './session.svelte'
  import { openEditList } from './editlist.svelte'
  import { toast } from './toast.svelte'
  import { rememberPoster } from './flip'
  import { errText } from './util'
  import { hideTitle, unhideTitle, isHidden } from './hidden.svelte'
  let {
    title, image = null, headers, status, progress = 0, total = null, caption = '', fraction, score = null, onopen, onplay, onremove, extra = [], badge, tip, mid, mkind = 'anime',
  }: {
    title: string
    image?: string | null
    headers?: [string, string][]
    status?: string
    progress?: number
    total?: number | null
    caption?: string
    fraction?: number
    /** AniList average, shown on the poster when given. */
    score?: number | null
    onopen: () => void
    /** Starts the title straight away; shown as a play button on the poster. */
    onplay?: () => void
    /** Takes the title off Continue; shown as a small × on the poster. */
    onremove?: () => void
    /** Extra right-click items, shown after Play. */
    extra?: MenuItem[]
    /** A small tag on the poster, e.g. whether the show is still airing. */
    badge?: { text: string; tone: 'live' | 'done' | 'soon' | 'warn' }
    /** Extra facts shown in a card when the pointer rests here. */
    tip?: Tip
    /** AniList id: with one, the hover card looks the facts up itself. */
    mid?: number
    mkind?: 'anime' | 'manga'
  } = $props()

  const names: Record<string, string> = {
    CURRENT: 'Current', PLANNING: 'Planning', COMPLETED: 'Completed', PAUSED: 'Paused', DROPPED: 'Dropped', REPEATING: 'Repeat',
  }
  const pad = (n: number, w: number) => String(n).padStart(w, '0')
  const width = $derived(total ? String(total).length : Math.max(2, String(progress).length))
  const counter = $derived(total ? `${pad(progress, width)}/${pad(total, width)}` : pad(progress, width))
  const fill = $derived(total ? Math.min(100, (progress / total) * 100) : 0)
  let loaded = $state(false)
  // clicking the card opens the title page; the play button plays. Settings can make the card itself play too.
  let root: HTMLElement | undefined = $state()
  // the status tag needs the title's airing state: asked for in batches once the card is close to the screen
  $effect(() => {
    if (!cards.badge || !mid || !root || info[mid]) return
    return watchCard(root, mid)
  })
  const shown = $derived.by(() => {
    if (!cards.badge) return undefined
    const b = badge ?? (mid && info[mid] ? statusBadge(info[mid].status, mkind, info[mid].aired, info[mid].total) : undefined)
    return b && (cards.badgeFinished || b.tone !== 'done') ? b : undefined
  })
  // the menu is built when it opens, so it always reflects the list as it is now
  function listItems(): MenuItem[] {
    if (!mid || !cards.listMenu) return []
    const m = { id: mid, kind: mkind, title, cover_url: image }
    const had = entryFor(mid, mkind)
    const put = (status: 'PLANNING' | 'CURRENT') => () => addToList(m, status).catch((e) => toast(errText(e), 'error'))
    const word = mkind === 'manga' ? 'reading' : 'watching'
    return [
      'sep',
      { label: 'Edit list', run: () => openEditList(m, total) },
      { label: had ? `On your list (${had.status.toLowerCase()})` : mkind === 'manga' ? 'Add to plan to read' : 'Add to plan to watch', run: put('PLANNING'), disabled: !!had },
      ...(had ? [] : [{ label: `Start ${word} (add to Current)`, run: put('CURRENT') }]),
      { label: 'Copy AniList link', run: () => navigator.clipboard.writeText(`https://anilist.co/${mkind}/${mid}`) },
    ]
  }
  function buildMenu(): MenuItem[] {
    const items: MenuItem[] = [{ label: 'Open', run: onopen }]
    if (onplay) items.push({ label: 'Play', run: onplay })
    if (onremove) items.push({ label: 'Remove from Continue', run: onremove })
    items.push(...listItems())
    if (mid) {
      const hid = isHidden(mkind, mid)
      items.push('sep', hid
        ? { label: 'Show again', run: () => unhideTitle(mkind, mid!) }
        : { label: 'Hide from browsing', run: () => hideTitle({ id: mid!, kind: mkind, title }) })
    }
    if (extra.length) items.push('sep', ...extra)
    items.push('sep', { label: 'Copy title', run: () => navigator.clipboard.writeText(title) })
    return items
  }
  function openMenu(e: MouseEvent) { hideTip(); showMenu(e, buildMenu()) }
  // the ⋯ button: the menu opens under it, so it works with the mouse and from the keyboard alike
  function openMenuFromButton(el: HTMLElement) {
    const r = el.getBoundingClientRect()
    hideTip()
    showMenu(new MouseEvent('contextmenu', { clientX: r.right, clientY: r.bottom }), buildMenu())
  }
  const source = $derived(tip ?? (mid ? mediaTip(mid) : undefined))
  const click = () => (behavior.cardClick === 'play' && onplay ? onplay() : onopen())
  const pct = (n: number) => `${Math.round(n)}%`
</script>

<div class="label" role="presentation" bind:this={root} onmouseenter={(e) => source && showTip(e.currentTarget, source)} onmouseleave={hideTip}
  oncontextmenu={openMenu}>
  <span class="artbox">
    <span class="art" class:ready={loaded}>
      {#if image}
        <img src={img(image, headers)} alt="" loading="lazy" decoding="async" onload={() => (loaded = true)} onerror={() => (loaded = true)} />
      {/if}
      {#if shown}<span class="badge {shown.tone}"><i></i>{shown.text}</span>{/if}
      {#if score}<span class="score legend">{pct(score)}</span>{/if}
    </span>
    <span class="tools">
      {#if onremove}<button class="tool" onclick={() => { hideTip(); onremove() }} aria-label="Remove {title} from Continue" title="Remove from Continue"><Icon name="close" size={13} /></button>{/if}
      <button class="tool" tabindex="-1" onclick={(e) => openMenuFromButton(e.currentTarget)} aria-label="More for {title}" title="More"><Icon name="more" size={15} /></button>
    </span>
    <button class="play" onclick={() => (onplay ?? onopen)()} aria-label="Play {title}" title="Play"><Icon name="play" size={20} /></button>
  </span>
  <span class="name">{title}</span>
  {#if status}
    <span class="meta" style="--c: var(--st-{status.toLowerCase()})">
      <i class="dot"></i><span>{names[status] ?? status}</span><span class="count">{counter}</span>
    </span>
    {#if total}<span class="bar" style="--c: var(--st-{status.toLowerCase()})"><i style="width: {fill}%"></i></span>{/if}
  {:else if caption}
    <span class="cap">{caption}</span>
    {#if fraction !== undefined && fraction > 0}<span class="bar" style="--c: var(--accent)"><i style="width: {fraction * 100}%"></i></span>{/if}
  {/if}

  <!-- the whole card is one button; the play and menu buttons sit on top of it, so no button is nested in another -->
  <button class="open" aria-label={title} onclick={() => { hideTip(); if (mid) rememberPoster(mid, root?.querySelector('.art')); click() }}
    onfocus={(e) => source && showTip(e.currentTarget, source, 700)} onblur={hideTip}></button>
</div>

<style>
  .label {
    position: relative; box-sizing: border-box; display: flex; flex-direction: column; gap: var(--s2); padding: 12px; border-radius: var(--card);
    background: color-mix(in oklch, var(--panel) 55%, transparent);
    content-visibility: auto; contain-intrinsic-size: 300px 260px;
    transition: background 0.2s, transform 0.28s var(--ease);
  }
  .label::after { content: ''; position: absolute; inset: 0; border-radius: inherit; pointer-events: none; box-shadow: 0 14px 30px oklch(0 0 0 / 0.35); opacity: 0; transition: opacity 0.28s; }
  .label:hover { background: var(--panel-2); transform: translateY(-4px); }
  .label:hover::after { opacity: 1; }
  .label:has(.open:focus-visible) { outline: 2px solid var(--accent); outline-offset: 2px; }
  .open { all: unset; position: absolute; inset: 0; z-index: 1; border-radius: inherit; cursor: pointer; }
  .art {
    position: relative; display: block; aspect-ratio: 2 / 3; border-radius: calc(var(--radius) - 2px); overflow: hidden;
    background: var(--panel-2); box-shadow: 0 8px 20px oklch(0 0 0 / 0.35);
  }
  .art:not(.ready) { background: var(--panel-2); } /* a still placeholder: hundreds of animated ones made scrolling stutter */
  img { display: block; width: 100%; height: 100%; object-fit: cover; }
  .badge {
    position: absolute; left: 8px; top: 8px; display: inline-flex; align-items: center; gap: 5px; padding: 2px 8px 2px 7px; border-radius: 99px;
    font-size: 0.72rem; font-weight: 700; letter-spacing: 0.02em; color: #fff; background: oklch(0.2 0.01 260 / 0.88); animation: badgein 0.2s var(--ease) backwards;
  }
  .badge i { width: 6px; height: 6px; border-radius: 50%; background: var(--c); }
  .badge.live { --c: oklch(0.78 0.17 150); }
  .badge.done { --c: oklch(0.75 0.03 260); }
  .badge.soon { --c: oklch(0.82 0.15 85); }
  .badge.warn { --c: oklch(0.68 0.2 25); }
  .score { position: absolute; left: 8px; bottom: 8px; padding: 2px 7px; border-radius: 99px; font-size: 0.72rem; color: #fff; background: oklch(0.12 0.01 var(--hue) / 0.78); }
  @keyframes badgein { from { opacity: 0; transform: translateY(-3px); } }
  .artbox { position: relative; display: block; }
  .tools { position: absolute; top: 8px; right: 8px; z-index: 2; display: flex; gap: 4px; opacity: 0; transition: opacity 0.14s; }
  .label:hover .tools, .tools:focus-within { opacity: 1; }
  .tool {
    all: unset; box-sizing: border-box; cursor: pointer; width: 1.8rem; height: 1.8rem; display: grid; place-items: center; border-radius: 99px;
    background: oklch(0.12 0.01 var(--hue) / 0.78); color: #fff; backdrop-filter: blur(6px);
  }
  .tool:hover { background: oklch(0.12 0.01 var(--hue) / 0.94); }
  .tool:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
  .play {
    all: unset; cursor: pointer; position: absolute; z-index: 2; right: 8px; bottom: 8px; width: 44px; height: 44px; border-radius: 50%;
    display: grid; place-items: center; background: var(--accent); color: var(--on-accent); box-shadow: 0 8px 18px oklch(0 0 0 / 0.45);
    opacity: 0; transform: translateY(8px); transition: opacity 0.2s, transform 0.2s;
  }
  .label:hover .play, .label:has(.open:focus-visible) .play, .play:focus-visible { opacity: 1; transform: none; }
  .play:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
  .play:hover { transform: scale(1.08) !important; }
  .name {
    font-size: 0.92rem; font-weight: 700; line-height: 1.3; margin-top: 2px;
    display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden;
  }
  .meta { display: flex; align-items: center; gap: 6px; font-size: 0.78rem; color: var(--dim); }
  .dot { width: 8px; height: 8px; border-radius: 50%; background: var(--c); flex: none; }
  .count { margin-left: auto; font-variant-numeric: tabular-nums; }
  .bar { height: 3px; border-radius: 99px; background: var(--line); overflow: hidden; }
  .bar i { display: block; height: 100%; background: var(--c); }
  .cap { color: var(--dim); font-size: 0.78rem; }
</style>
