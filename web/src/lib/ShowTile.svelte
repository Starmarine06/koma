<script lang="ts">
  import * as api from './api'
  import Icon from './Icon.svelte'
  import { countdown } from './util'
  import { showMenu } from './ctxmenu.svelte'
  import { showTip, hideTip, type Tip } from './tipstate.svelte'
  import { cards } from './behavior.svelte'
  import { entryFor, addToList } from './session.svelte'
  import { openEditList } from './editlist.svelte'
  import { toast } from './toast.svelte'
  import { errText } from './util'
  import { hideTitle, unhideTitle, isHidden } from './hidden.svelte'
  let { card, watching = false, ontoggle, onopen }: { card: api.Card; watching?: boolean; ontoggle: () => void; onopen: () => void } = $props()

  let loaded = $state(false)
  const total = $derived(card.episodes ?? card.chapters)
  const meta = $derived(
    [card.format?.replaceAll('_', ' '), total ? `${total} ${card.chapters && !card.episodes ? 'ch' : 'eps'}` : null, card.score ? `${card.score}%` : null].filter(Boolean).join(' · '),
  )
  const note = $derived.by(() => {
    if (card.next_airing) return `Ep ${card.next_airing.episode} ${countdown(card.next_airing.at)}`
    if (card.status === 'NOT_YET_RELEASED') return card.start ? `Starts ${card.start}` : 'Not yet out'
    if (card.status === 'FINISHED') return 'Complete'
    return ''
  })
  // the card already carries what the hover card needs
  const tip = $derived.by((): Tip => {
    const unit = card.chapters && !card.episodes ? 'Chapters' : 'Episodes'
    const facts: [string, string][] = []
    const nice = (x: string) => x.replaceAll('_', ' ').toLowerCase().replace(/^./, (c) => c.toUpperCase())
    if (card.status) facts.push(['Status', card.next_airing && card.status === 'RELEASING' ? `Airing · ${card.next_airing.episode - 1}${total ? ` of ${total}` : ''} out` : nice(card.status)])
    if (card.next_airing) facts.push(['Next episode', `Ep ${card.next_airing.episode} ${countdown(card.next_airing.at)}`])
    else if (card.start) facts.push(['Starts', card.start])
    if (card.format) facts.push(['Format', nice(card.format)])
    if (total) facts.push([unit, String(total)])
    if (card.score) facts.push(['AniList score', `${card.score}%`])
    return { title: card.media.title, facts, genres: card.genres?.slice(0, 4) }
  })
  const listItems = (): import('./ctxmenu.svelte').MenuItem[] => {
    if (!cards.listMenu) return []
    const m = card.media
    const had = entryFor(m.id, m.kind)
    const put = (s: 'PLANNING' | 'CURRENT') => () => addToList(m, s).catch((e) => toast(errText(e), 'error'))
    return [
      'sep',
      { label: 'Edit list', run: () => openEditList(m, total) },
      { label: had ? `On your list (${had.status.toLowerCase()})` : 'Add to plan to watch', run: put('PLANNING'), disabled: !!had },
      ...(had ? [] : [{ label: 'Start watching (add to Current)', run: put('CURRENT') }]),
      { label: 'Copy AniList link', run: () => navigator.clipboard.writeText(`https://anilist.co/${m.kind}/${m.id}`) },
    ]
  }
  function buildMenu(): import('./ctxmenu.svelte').MenuItem[] {
    const hid = isHidden(card.media.kind, card.media.id)
    return [
      { label: 'Open', run: onopen },
      ...(card.status !== 'FINISHED' && card.status !== 'CANCELLED' ? [{ label: watching ? 'Stop notifying me' : 'Tell me when it’s out', run: ontoggle }] : []),
      ...listItems(),
      'sep',
      hid
        ? { label: 'Show again', run: () => unhideTitle(card.media.kind, card.media.id) }
        : { label: 'Hide from browsing', run: () => hideTitle({ id: card.media.id, kind: card.media.kind, title: card.media.title }) },
      { label: 'Copy title', run: () => navigator.clipboard.writeText(card.media.title) },
    ]
  }
  function openMenu(e: MouseEvent) { hideTip(); showMenu(e, buildMenu()) }
  function openMenuFromButton(el: HTMLElement) {
    const r = el.getBoundingClientRect()
    hideTip()
    showMenu(new MouseEvent('contextmenu', { clientX: r.right, clientY: r.bottom }), buildMenu())
  }
  const waiting = $derived(!card.next_airing && card.status === 'NOT_YET_RELEASED')
</script>

<div class="tile" role="presentation" onmouseenter={(e) => showTip(e.currentTarget, tip)} onmouseleave={hideTip}
  oncontextmenu={openMenu}>
  <button class="open" onclick={() => { hideTip(); onopen() }} onfocus={(e) => showTip(e.currentTarget, tip, 700)} onblur={hideTip}>
    <span class="art" class:ready={loaded}>
      {#if card.media.cover_url}
        <img src={api.img(card.media.cover_url)} alt="" loading="lazy" decoding="async" onload={() => (loaded = true)} onerror={() => (loaded = true)} />
      {/if}
      {#if note}<span class="note legend" class:soon={waiting}>{note}</span>{/if}
    </span>
    <span class="name">{card.media.title}</span>
    <span class="meta dim">{meta || ' '}</span>
  </button>
  <button class="bell more" tabindex="-1" onclick={(e) => openMenuFromButton(e.currentTarget)} aria-label="More for {card.media.title}" title="More">
    <Icon name="more" size={15} />
  </button>
  {#if card.status !== 'FINISHED' && card.status !== 'CANCELLED'}
    <button class="bell" class:on={watching} onclick={ontoggle} aria-pressed={watching}
      title={watching ? 'Stop notifying me' : 'Tell me when this is fully released'} aria-label={watching ? 'Stop notifying me' : 'Tell me when this is fully released'}>
      <Icon name="bell" size={15} />
    </button>
  {/if}
</div>

<style>
  .tile { position: relative; content-visibility: auto; contain-intrinsic-size: 300px 240px; }
  .open { all: unset; box-sizing: border-box; cursor: pointer; display: flex; flex-direction: column; gap: 4px; width: 100%; padding: 12px; border-radius: var(--card); background: color-mix(in oklch, var(--panel) 55%, transparent); transition: background 0.2s; }
  .art { position: relative; display: block; aspect-ratio: 2 / 3; border-radius: 6px; overflow: hidden; background: var(--panel-2); box-shadow: 0 8px 20px oklch(0 0 0 / 0.35); }
  .art:not(.ready) { background: var(--panel-2); } /* a still placeholder: hundreds of animated ones made scrolling stutter */
  .open:hover { background: var(--panel-2); }
  .open:focus-visible { outline: 2px solid var(--accent); outline-offset: 3px; border-radius: var(--radius); }
  img { display: block; width: 100%; height: 100%; object-fit: cover; }
  .note { position: absolute; left: 0; right: 0; bottom: 0; padding: 14px var(--s2) 6px; color: #fff; background: linear-gradient(transparent, oklch(0 0 0 / 0.82)); font-size: 0.76rem; }
  .note.soon { color: var(--accent); }
  .name { font-size: 0.9rem; font-weight: 700; line-height: 1.3; margin-top: var(--s1); display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; min-height: 2.2em; }
  .meta { font-size: 0.74rem; }
  .bell {
    position: absolute; top: 18px; right: 18px; width: 1.9rem; height: 1.9rem; display: grid; place-items: center; cursor: pointer;
    border-radius: 99px; border: 1px solid oklch(1 0 0 / 0.18); background: oklch(0.12 0.01 var(--hue) / 0.72); color: #fff; backdrop-filter: blur(6px);
    opacity: 0; transition: opacity 0.14s, background 0.14s, transform 0.1s;
  }
  .bell.more { right: 54px; }
  .tile:hover .bell, .bell:focus-visible, .bell.on { opacity: 1; }
  .tile:hover .bell.more { opacity: 1; }
  .bell:hover { background: oklch(0.12 0.01 var(--hue) / 0.92); }
  .bell:active { transform: scale(0.94); }
  .bell.on { background: var(--accent); border-color: var(--accent); color: var(--on-accent); }
</style>
