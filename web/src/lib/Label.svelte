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
  let {
    title, image = null, headers, status, progress = 0, total = null, caption = '', fraction, onopen, onplay, extra = [], badge, tip, mid, mkind = 'anime',
  }: {
    title: string
    image?: string | null
    headers?: [string, string][]
    status?: string
    progress?: number
    total?: number | null
    caption?: string
    fraction?: number
    onopen: () => void
    /** Starts the title straight away; shown as a play button on the poster. */
    onplay?: () => void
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
  const listItems = $derived.by((): MenuItem[] => {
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
  })
  const source = $derived(tip ?? (mid ? mediaTip(mid) : undefined))
  const click = () => (behavior.cardClick === 'play' && onplay ? onplay() : onopen())
  const key = (e: KeyboardEvent) => { if (e.target === e.currentTarget && (e.key === 'Enter' || e.key === ' ')) { e.preventDefault(); click() } }
</script>

<div class="label" bind:this={root} role="button" tabindex="0" onclick={() => { hideTip(); if (mid) rememberPoster(mid, root?.querySelector('.art')); click() }} onkeydown={key} title={source ? undefined : title}
  onmouseenter={(e) => source && showTip(e.currentTarget, source)} onmouseleave={hideTip} onfocus={(e) => source && showTip(e.currentTarget, source, 700)} onblur={hideTip}
  oncontextmenu={(e) => { hideTip(); showMenu(e, [{ label: 'Open', run: onopen }, ...(onplay ? [{ label: 'Play', run: onplay }] : []), ...listItems, ...(extra.length ? ['sep' as const, ...extra] : []), 'sep', { label: 'Copy title', run: () => navigator.clipboard.writeText(title) }]) }}>
  <span class="art" class:ready={loaded}>
    {#if image}
      <img src={img(image, headers)} alt="" loading="lazy" decoding="async" onload={() => (loaded = true)} onerror={() => (loaded = true)} />
    {/if}
    {#if shown}<span class="badge {shown.tone}"><i></i>{shown.text}</span>{/if}
    <button class="play" onclick={(e) => { e.stopPropagation(); (onplay ?? onopen)() }} aria-label="Play {title}" title="Play"><Icon name="play" size={20} /></button>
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
</div>

<style>
  .label {
    all: unset; box-sizing: border-box; cursor: pointer; display: flex; flex-direction: column; gap: var(--s2); position: relative;
    padding: 12px; border-radius: var(--card); background: color-mix(in oklch, var(--panel) 55%, transparent);
    content-visibility: auto; contain-intrinsic-size: 300px 260px;
    transition: background 0.2s, transform 0.28s var(--ease);
  }
  .label::after { content: ''; position: absolute; inset: 0; border-radius: inherit; pointer-events: none; box-shadow: 0 14px 30px oklch(0 0 0 / 0.35); opacity: 0; transition: opacity 0.28s; }
  .label:hover { background: var(--panel-2); transform: translateY(-4px); }
  .label:hover::after { opacity: 1; }
  .label:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
  .art {
    position: relative; display: block; aspect-ratio: 2 / 3; border-radius: calc(var(--radius) - 2px); overflow: hidden;
    background: var(--panel-2); box-shadow: 0 8px 20px oklch(0 0 0 / 0.35);
  }
  .art:not(.ready) { background: var(--panel-2); } /* a still placeholder: hundreds of animated ones made scrolling stutter */
  img { display: block; width: 100%; height: 100%; object-fit: cover; }
  .badge {
    position: absolute; left: 8px; top: 8px; display: inline-flex; align-items: center; gap: 5px; padding: 2px 8px 2px 7px; border-radius: 99px;
    font-size: 0.68rem; font-weight: 700; letter-spacing: 0.02em; color: #fff; background: oklch(0.2 0.01 260 / 0.88); animation: badgein 0.2s var(--ease) backwards;
  }
  .badge i { width: 6px; height: 6px; border-radius: 50%; background: var(--c); }
  .badge.live { --c: oklch(0.78 0.17 150); }
  .badge.done { --c: oklch(0.75 0.03 260); }
  .badge.soon { --c: oklch(0.82 0.15 85); }
  .badge.warn { --c: oklch(0.68 0.2 25); }
  @keyframes badgein { from { opacity: 0; transform: translateY(-3px); } }
  .play {
    all: unset; cursor: pointer; position: absolute; right: 8px; bottom: 8px; width: 44px; height: 44px; border-radius: 50%;
    display: grid; place-items: center; background: var(--accent); color: var(--on-accent); box-shadow: 0 8px 18px oklch(0 0 0 / 0.45);
    opacity: 0; transform: translateY(8px); transition: opacity 0.2s, transform 0.2s;
  }
  .label:hover .play, .label:focus-visible .play, .play:focus-visible { opacity: 1; transform: none; }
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
