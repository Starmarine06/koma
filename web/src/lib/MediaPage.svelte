<script lang="ts">
  import { LIST_NOT_READY } from './listgate'
  import { untrack } from 'svelte'
  import * as api from './api'
  import Icon from './Icon.svelte'
  import SourceView from './SourceView.svelte'
  import { session, entryFor, setProgress, rate } from './session.svelte'
  import ScoreInput from './ScoreInput.svelte'
  import { asFormat, scoreText } from './scores'
  import { matches, loadMatches, matchTitle } from './match.svelte'
  import { data } from './data.svelte'
  import { errText, countdown, finishEstimate, whenText, dateText } from './util'
  import { watching, toggleWatch } from './watch.svelte'
  import { toast } from './toast.svelte'
  import { go } from './nav.svelte'
  import { resolveSource } from './resolve'
  import Label from './Label.svelte'
  import { invoke } from '@tauri-apps/api/core'
  import { playCard } from './playback.svelte'
  import { openMedia, openPerson } from './nav.svelte'
  import { peekPoster, takePoster, flyPoster } from './flip'
  import { showMenu } from './ctxmenu.svelte'
  import { openEditList } from './editlist.svelte'

  let { id, kind }: { id: number; kind: api.Kind } = $props()

  let d = $state<api.MediaDetail | null>(null)
  let error = $state('')
  let saving = $state(false)

  // source picker
  let link = $state<api.Link | null>(null)
  let srcId = $state('')
  let q = $state('')
  let results = $state<api.Entry[]>([])
  let searching = $state(false)
  let searchError = $state('')
  let searched = $state(false)
  // automatic linking
  let resolving = $state('')
  let triedAll = $state<string[]>([])
  let linkChecked = $state(false)
  let noAuto = false

  const mine = $derived(data.sources.filter((s) => s.kind === kind))
  const entry = $derived(entryFor(id, kind))
  const total = $derived(d ? (kind === 'anime' ? d.episodes : d.chapters) : null)
  const unit = $derived(kind === 'anime' ? 'episodes' : 'chapters')
  let more = $state(false)
  // coming from a card: its poster is shown at once and flown into place, so the page opens with motion even while details load
  const cover0 = untrack(() => peekPoster(id)?.src ?? null)
  let flying = $state(false)
  $effect(() => {
    const f = takePoster(id)
    if (!f) return
    flying = true
    let run: ReturnType<typeof flyPoster> | undefined
    const raf = requestAnimationFrame(() => {
      const slot = document.querySelector('.hero [data-poster]')
      if (!slot) { flying = false; return }
      run = flyPoster(f, slot.getBoundingClientRect())
      run.done.then(() => (flying = false))
    })
    return () => { cancelAnimationFrame(raf); run?.cancel(); flying = false }
  })
  const copy = (t: string, what: string) => navigator.clipboard.writeText(t).then(() => toast(`Copied ${what}`, 'ok', 1800)).catch(() => toast('Couldn’t copy.', 'error'))
  const aniLink = (type: string, i: number) => `https://anilist.co/${type}/${i}`
  /** Right-click on a credit: open it, copy the name, copy the AniList link. */
  const creditMenu = (e: MouseEvent, k: api.PersonKind, i: number, name: string) =>
    showMenu(e, [{ label: 'Open', run: () => openPerson(k, i, name) }, 'sep', { label: 'Copy name', run: () => copy(name, 'name') }, { label: 'Copy AniList link', run: () => copy(aniLink(k, i), 'link') }])
  const titleMenu = (e: MouseEvent) => d && showMenu(e, [
    { label: 'Edit list', run: () => openEditList(d!, total) },
    'sep',
    { label: 'Copy title', run: () => copy(d!.title, 'title') },
    ...(native && native !== d.title ? [{ label: 'Copy native title', run: () => copy(native!, 'native title') }] : []),
    { label: 'Copy AniList link', run: () => copy(aniLink(kind, d!.id), 'link') },
  ])
  const animators = $derived((d?.studio_list ?? []).filter((x) => x.animation))
  const producers = $derived((d?.studio_list ?? []).filter((x) => !x.animation))
  const info = $derived(d ? ([
    ['Format', d.format?.replaceAll('_', ' ').toLowerCase()],
    ['Source', d.origin],
    ['Status', d.status?.replaceAll('_', ' ').toLowerCase()],
    ['Aired', d.started ? (d.ended && d.ended !== d.started ? `${d.started} to ${d.ended}` : d.started) : null],
    ['Season', d.season && d.season_year ? `${d.season[0]}${d.season.slice(1).toLowerCase()} ${d.season_year}` : null],
    [kind === 'anime' ? 'Episodes' : 'Chapters', total ? String(total) : null],
    ['Length', d.duration && kind === 'anime' ? `${d.duration} min per episode` : null],
    ['Popularity', d.popularity ? `${d.popularity.toLocaleString()} users` : null],
    ['Favourites', d.favourites ? d.favourites.toLocaleString() : null],
  ] as [string, string | null | undefined][]).filter((r) => r[1]) as [string, string][] : [])
  const native = $derived(d?.alt_titles?.find((t) => /[\u3040-\u30ff\u4e00-\u9fff\uac00-\ud7af]/.test(t)))
  const facts = $derived(d ? [
    d.format?.replaceAll('_', ' '),
    d.season && d.season_year ? `${d.season[0]}${d.season.slice(1).toLowerCase()} ${d.season_year}` : d.season_year,
    total ? `${total} ${unit}${d.duration && kind === 'anime' ? ` × ${d.duration} min` : ''}` : null,
    d.studios?.[0],
    d.status?.replaceAll('_', ' ').toLowerCase(),
    d.popularity ? `${d.popularity.toLocaleString()} watching` : null,
  ].filter(Boolean) as string[] : [])

  $effect(() => {
    d = null
    error = ''
    link = null
    results = []
    searched = false
    linkChecked = false
    triedAll = []
    resolving = ''
    noAuto = false
    api.mediaDetail(id).then((r) => { d = r; q = r.title }).catch((e) => (error = errText(e)))
    api.linkGet(id, kind).then(async (l) => {
      link = l
      if (l) srcId = l.source_id
      else srcId = (await api.settingGet('pref_source_' + kind).catch(() => null)) || (await api.settingGet('last_source_' + kind).catch(() => null)) || ''
    }).catch(() => {}).finally(() => (linkChecked = true))
  })
  // no source chosen yet: look through the installed ones, preferred first, until one has the title
  $effect(() => {
    if (!linkChecked || link || !d || noAuto || resolving || triedAll.length || mine.length === 0) return
    const names = [d.title, ...d.alt_titles]
    untrack(() => autoResolve(names))
  })
  async function autoResolve(title: string[]) {
    if ((await api.settingGet('auto_link').catch(() => '1')) === '0') { triedAll = ['(automatic linking is off)']; return }
    resolving = '…'
    try {
      const { hit, tried } = await resolveSource(kind, title, { onTry: (n) => (resolving = n) })
      if (hit) {
        const l: api.Link = { media_id: id, kind, source_id: hit.source.id, url: hit.entry.url, title: hit.entry.title }
        await api.linkSet(l)
        srcId = hit.source.id
        link = l
        toast(`Found in ${hit.source.name}`, 'ok', 3000)
      } else {
        triedAll = tried
      }
    } catch (e) {
      triedAll = [errText(e)]
    } finally {
      resolving = ''
    }
  }
  $effect(() => { if (!srcId && mine.length) srcId = mine[0].id })

  async function bump(delta: number) {
    if (!d) return
    // until the list has loaded, the progress on screen is not the real one: nothing is counted from it
    if (!session.listsReady) { toast(LIST_NOT_READY, 'info', 5000); return }
    const next = Math.max(0, (entry?.progress ?? 0) + delta)
    if (total !== null && next > total) return
    saving = true
    try { await setProgress(d, next, total, true) } catch (e) { toast('Couldn’t sync: ' + errText(e), 'error') } finally { saving = false }
  }

  // how much you'd like it
  $effect(() => { if (kind === 'anime' && session.user) loadMatches([id]) })
  const match = $derived(matches[id])
  const finish = $derived(d ? finishEstimate(d.next_airing, d.episodes) : null)
  const scoreFormat = $derived(asFormat(session.user?.score_format))
  async function setScore(raw: number) {
    if (!d) return
    try { await rate(d, raw); toast(raw ? `Scored ${scoreText(raw, scoreFormat)}` : 'Score cleared', 'ok', 2500) } catch (e) { toast('Couldn’t save the score: ' + errText(e), 'error') }
  }

  async function find() {
    if (!srcId || !q.trim()) return
    searching = true
    searchError = ''
    searched = true
    api.settingSet('last_source_' + kind, srcId).catch(() => {})
    try {
      results = (await api.srcSearch(srcId, q.trim(), 1)).entries
    } catch (e) {
      searchError = errText(e)
      results = []
    } finally {
      searching = false
    }
  }

  async function choose(e: api.Entry) {
    const l: api.Link = { media_id: id, kind, source_id: srcId, url: e.url, title: e.title }
    await api.linkSet(l)
    link = l
  }
  async function unlink() {
    await api.linkClear(id, kind)
    noAuto = true
    link = null
  }
  const notifyToggle = () => d && toggleWatch({ id: d.id, kind, title: d.title, cover: d.cover_url })
  const plain = (s: string) => s.replace(/<[^>]*>/g, ' ').replace(/\s+/g, ' ').trim()
  const srcName = (sid: string) => data.sources.find((s) => s.id === sid)?.name ?? 'source'
</script>

<div class="page">
  {#if error}
    <div class="empty panel"><h2>Couldn’t load this title</h2><p class="err selectable">{error}</p></div>
  {:else if !d}
    <div class="hero">
      <div class="bg"></div><div class="fade"></div>
      {#if cover0}<img class="poster" data-poster src={cover0} alt="" style:opacity={flying ? 0 : 1} />{:else}<div class="skeleton poster" data-poster style="aspect-ratio: 2/3"></div>{/if}
      <div class="skeleton" style="flex:1; height: 12rem"></div>
    </div>
  {:else}
    <div class="hero">
      <div class="bg" style="background-image: url({api.img(d.banner ?? d.cover_url)})"></div>
      <div class="fade"></div>
      {#if d.cover_url}<img class="poster" data-poster src={api.img(d.cover_url)} alt="" style:opacity={flying ? 0 : 1} />{/if}
      <div class="meta">
        <h1 class="selectable" oncontextmenu={titleMenu}>{d.title}</h1>
        {#if native && native !== d.title}<p class="alt selectable">{native}</p>{/if}
        <div class="facts">
          {#if d.score}<span class="score" style="--p: {d.score}" title="Average score on AniList"><b>{d.score}</b></span>{/if}
          {#if match?.matched}<span class="match" title={matchTitle(match)}><b>{match.matched}%</b> match for you</span>{/if}
          {#each facts as f}<span class="fact">{f}</span>{/each}
        </div>
        <div class="tags">
          {#each d.genres as g}<span class="chip">{g}</span>{/each}
          {#each (d.tags ?? []).filter((t) => !(d?.genres ?? []).includes(t)).slice(0, 6) as t}<span class="chip soft">{t}</span>{/each}
        </div>
        <p class="desc selectable" class:open={more}>{d.description ? plain(d.description) : 'No description.'}</p>
        {#if d.description && plain(d.description).length > 340}<button class="btn ghost more" onclick={() => (more = !more)}>{more ? 'Show less' : 'Read more'}</button>{/if}

        <div class="acts">
          {#if mine.length}
            <button class="btn primary" onclick={() => playCard(d!.id, kind, d!.title, d!.cover_url)}>
              <Icon name={kind === 'anime' ? 'play' : 'read'} size={16} /> {entry?.progress ? 'Continue' : kind === 'anime' ? 'Start watching' : 'Start reading'}
            </button>
          {/if}
          {#if d.trailer}<button class="btn" onclick={() => invoke('plugin:opener|open_url', { url: d?.trailer })}><Icon name="external" size={15} /> Trailer</button>{/if}
          {#if d.status !== 'FINISHED' && d.status !== 'CANCELLED'}
            {@const w = watching(d.id, kind)}
            <button class="btn" class:primary={!!w} onclick={notifyToggle} aria-pressed={!!w}><Icon name="bell" size={15} /> {w ? 'We’ll tell you when it’s out' : 'Tell me when it’s out'}</button>
            {#if !d.next_airing && d.status === 'NOT_YET_RELEASED'}<span class="dim">Not out yet</span>{/if}
          {/if}
        </div>
        {#if d.next_airing}
          <div class="air panel">
            <div><small class="dim legend">Next episode</small><strong>Ep {d.next_airing.episode} {countdown(d.next_airing.at)}</strong><small class="dim">{whenText(d.next_airing.at)}</small></div>
            {#if finish}<div><small class="dim legend">Expected finish</small><strong>{dateText(finish)}</strong><small class="dim" title="Assumes one episode a week from the next one, with no breaks">estimate, weekly releases</small></div>{/if}
          </div>
        {/if}

        {#if session.user}
          <div class="prog panel">
            <button class="btn icon" disabled={saving || !entry?.progress} onclick={() => bump(-1)} aria-label="One less"><Icon name="minus" size={16} /></button>
            <div class="num">
              <strong class="legend">{entry?.progress ?? 0}{total ? ` / ${total}` : ''}</strong>
              <small class="dim">{unit} {kind === 'anime' ? 'watched' : 'read'}{entry ? ` · ${entry.status.toLowerCase()}` : ' · not on your list'}</small>
            </div>
            <button class="btn icon" disabled={saving || (total !== null && (entry?.progress ?? 0) >= total)} onclick={() => bump(1)} aria-label="One more"><Icon name="plus" size={16} /></button>
          </div>
          {#if entry}
            <div class="rate panel">
              <div class="num"><strong class="legend">Your score</strong><small class="dim">{entry.score ? `${scoreText(entry.score, scoreFormat)} on AniList` : 'not scored yet'}</small></div>
              <ScoreInput format={scoreFormat} value={entry.score ?? 0} onchange={setScore} />
            </div>
          {/if}
        {:else}
          <p class="dim">Sign in under Settings to track progress. <button class="btn ghost" onclick={() => go('settings')}>Open Settings</button></p>
        {/if}
      </div>
    </div>

    <section class="src">
      <div class="head">
        <h2 class="legend">{kind === 'anime' ? 'Watch' : 'Read'}</h2>
        {#if link}<button class="btn ghost" onclick={unlink}><Icon name="link" size={15} /> {srcName(link.source_id)} · change</button>{/if}
      </div>

      {#if mine.length === 0}
        <div class="empty panel">
          <h2>No {kind} sources yet</h2>
          <p>Koma doesn’t include any. Add a repo you trust under Settings, install a source, and it shows up here.</p>
          <button class="btn primary" onclick={() => go('settings')}>Open Settings</button>
        </div>
      {:else if link}
        <SourceView sourceId={link.source_id} url={link.url} {kind} title={d.title} media={d} malId={d.mal_id} {total} cover={d.cover_url} />
      {:else if resolving}
        <div class="empty panel" role="status">
          <h2>Looking for this {kind === 'anime' ? 'show' : 'title'} in your sources…</h2>
          <p>Checking {resolving}. Koma tries your preferred source first, then the others, until one has it.</p>
          <div class="skeleton" style="height: 6px; width: 100%"></div>
        </div>
      {:else}
        {#if triedAll.length}
          <p class="dim pad">Not found automatically{triedAll[0].startsWith('(') ? '' : ` in ${triedAll.join(', ')}`}. Search by hand below.</p>
        {/if}
        <div class="find panel">
          <select class="field" bind:value={srcId} aria-label="Source">
            {#each mine as s}<option value={s.id}>{s.name} ({s.lang})</option>{/each}
          </select>
          <input class="field" bind:value={q} placeholder="Title to search for" aria-label="Title to search for" onkeydown={(e) => e.key === 'Enter' && find()} />
          <button class="btn primary" onclick={find} disabled={searching}><Icon name="browse" size={16} /> {searching ? 'Searching…' : 'Find'}</button>
        </div>
        {#if searchError}
          <p class="err selectable pad">{searchError}</p>
        {:else if searched && !searching && results.length === 0}
          <p class="dim pad">Nothing matched. Try a shorter or alternate title, or another source.</p>
        {/if}
        <div class="results">
          {#each results as r}
            <button class="res" onclick={() => choose(r)}>
              {#if r.image}<img src={api.img(r.image)} alt="" loading="lazy" />{:else}<span class="ph"></span>{/if}
              <span class="selectable">{r.title}</span>
            </button>
          {/each}
        </div>
      {/if}
    </section>

    {#if info.length || animators.length || producers.length}
      <section class="extra">
        <h2 class="legend">Information</h2>
        <dl class="info panel">
          {#each info as [k, v]}<dt>{k}</dt><dd class="selectable">{v}</dd>{/each}
          {#if animators.length}
            <dt>Studio</dt>
            <dd>{#each animators as st}<button class="lnk" onclick={() => openPerson('studio', st.id, st.name)} oncontextmenu={(e) => creditMenu(e, 'studio', st.id, st.name)}>{st.name}</button>{/each}</dd>
          {/if}
          {#if producers.length}
            <dt>Producers</dt>
            <dd>{#each producers as st}<button class="lnk" onclick={() => openPerson('studio', st.id, st.name)} oncontextmenu={(e) => creditMenu(e, 'studio', st.id, st.name)}>{st.name}</button>{/each}</dd>
          {/if}
        </dl>
      </section>
    {/if}
    {#if d.cast?.length}
      <section class="extra">
        <h2 class="legend">Characters and voice actors</h2>
        <div class="cast">
          {#each d.cast as c (c.id)}
            <div class="duo panel">
              <button class="who" onclick={() => openPerson('character', c.id, c.name)} oncontextmenu={(e) => creditMenu(e, 'character', c.id, c.name)}>
                {#if c.image}<img src={api.img(c.image)} alt="" loading="lazy" />{:else}<span class="ph"></span>{/if}
                <span class="nm"><b>{c.name}</b><small class="dim">{c.role ?? ''}</small></span>
              </button>
              {#if c.voice}
                <button class="who right" onclick={() => openPerson('staff', c.voice!.id, c.voice!.name)} oncontextmenu={(e) => creditMenu(e, 'staff', c.voice!.id, c.voice!.name)}>
                  <span class="nm"><b>{c.voice.name}</b><small class="dim">Japanese</small></span>
                  {#if c.voice.image}<img src={api.img(c.voice.image)} alt="" loading="lazy" />{:else}<span class="ph"></span>{/if}
                </button>
              {/if}
            </div>
          {/each}
        </div>
      </section>
    {/if}
    {#if d.staff?.length}
      <section class="extra">
        <h2 class="legend">Staff</h2>
        <div class="crew">
          {#each d.staff as p (p.id + (p.role ?? ''))}
            <button class="who panel" onclick={() => openPerson('staff', p.id, p.name)} oncontextmenu={(e) => creditMenu(e, 'staff', p.id, p.name)}>
              {#if p.image}<img src={api.img(p.image)} alt="" loading="lazy" />{:else}<span class="ph"></span>{/if}
              <span class="nm"><b>{p.name}</b><small class="dim">{p.role ?? ''}</small></span>
            </button>
          {/each}
        </div>
      </section>
    {/if}

    {#if d.related?.length}
      <section class="extra">
        <h2 class="legend">Related</h2>
        <div class="rel">
          {#each d.related as r (r.media.id + r.relation)}
            <button class="relc" onclick={() => openMedia(r.media.id, r.media.kind)}>
              {#if r.media.cover_url}<img src={api.img(r.media.cover_url)} alt="" loading="lazy" />{/if}
              <span class="rt"><small class="dim legend">{r.relation}{r.format ? ' · ' + r.format.replaceAll('_', ' ').toLowerCase() : ''}</small><span>{r.media.title}</span></span>
            </button>
          {/each}
        </div>
      </section>
    {/if}
    {#if d.similar?.length}
      <section class="extra">
        <h2 class="legend">More like this</h2>
        <div class="shelf">
          {#each d.similar as m (m.id)}
            <Label mid={m.id} mkind={m.kind} title={m.title} image={m.cover_url} caption={m.kind === 'anime' ? 'Anime' : 'Manga'} onopen={() => openMedia(m.id, m.kind)} onplay={() => playCard(m.id, m.kind, m.title, m.cover_url)} />
          {/each}
        </div>
      </section>
    {/if}
  {/if}
</div>

<style>
  /* the title's details arrive one after another once they've loaded */
  .meta > :global(*) { animation: rise 0.5s var(--ease) backwards; }
  .meta > :nth-child(1) { animation-delay: 0.05s; } .meta > :nth-child(2) { animation-delay: 0.09s; } .meta > :nth-child(3) { animation-delay: 0.13s; }
  .meta > :nth-child(4) { animation-delay: 0.17s; } .meta > :nth-child(5) { animation-delay: 0.21s; } .meta > :nth-child(6) { animation-delay: 0.25s; }
  .meta > :nth-child(n + 7) { animation-delay: 0.3s; }
  .extra { animation: rise 0.55s var(--ease) 0.2s backwards; }
  @media (prefers-reduced-motion: reduce) { .meta > :global(*), .extra { animation: none; } }
  .info { display: grid; grid-template-columns: max-content 1fr; gap: 6px var(--s5); margin: 0; padding: var(--s4); font-size: 0.9rem; }
  .info dt { color: var(--dim); }
  .info dd { margin: 0; display: flex; flex-wrap: wrap; gap: 2px var(--s3); }
  .lnk { all: unset; cursor: pointer; color: var(--accent); }
  .lnk:hover { text-decoration: underline; }
  .lnk:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; border-radius: 3px; }
  .cast { display: grid; grid-template-columns: repeat(auto-fill, minmax(300px, 1fr)); gap: var(--s3); }
  .crew { display: grid; grid-template-columns: repeat(auto-fill, minmax(230px, 1fr)); gap: var(--s3); }
  .duo { display: flex; justify-content: space-between; gap: var(--s2); padding: 0; overflow: hidden; }
  .who { all: unset; box-sizing: border-box; cursor: pointer; display: flex; align-items: center; gap: var(--s3); min-width: 0; padding: var(--s2) var(--s3) var(--s2) var(--s2); transition: background 0.15s; }
  .duo .who { flex: 1; }
  .who:hover { background: var(--panel-2); }
  .who:focus-visible { outline: 2px solid var(--accent); outline-offset: -2px; }
  .who.right { text-align: right; justify-content: flex-end; }
  .who img, .who .ph { width: 46px; height: 64px; object-fit: cover; border-radius: 6px; flex: none; background: var(--panel-2); }
  .nm { display: grid; min-width: 0; }
  .nm b { font-size: 0.88rem; line-height: 1.25; overflow: hidden; text-overflow: ellipsis; display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; }
  .nm small { font-size: 0.75rem; }
  .hero { position: relative; display: flex; gap: var(--s5); padding: var(--s6) var(--s5) var(--s5); margin: calc(var(--s5) * -1) calc(var(--s6) * -1) var(--s6); isolation: isolate; overflow: hidden; }
  .hero .bg { position: absolute; inset: -30px; z-index: -2; background-size: cover; background-position: center 25%; filter: blur(26px) saturate(1.2); opacity: 0.55; animation: fade 0.8s var(--ease); }
  /* the top edge is the page's own theme glow, so there is no seam where the banner starts; the banner fades in below it and melts into the page at the bottom */
  .hero .fade { position: absolute; inset: 0; z-index: -1; background: linear-gradient(to bottom, var(--glow, var(--bg)) 0, color-mix(in oklch, var(--glow, var(--bg)) 55%, transparent) 30%, transparent 55%, var(--bg) 100%); }
  .poster { width: 220px; border-radius: calc(var(--radius) + 2px); box-shadow: 0 24px 60px oklch(0 0 0 / 0.6); align-self: flex-start; flex: none; }
  .meta { min-width: 0; display: grid; gap: var(--s3); align-content: start; }
  h1 { font-size: 2.1rem; line-height: 1.1; margin: 0; letter-spacing: -0.02em; }
  .alt { margin: 0; color: var(--dim); font-size: 0.95rem; }
  .facts { display: flex; flex-wrap: wrap; gap: var(--s2) var(--s3); align-items: center; }
  .fact { font-size: 0.82rem; color: var(--dim); }
  .fact:not(:last-child)::after { content: '·'; margin-left: var(--s3); opacity: 0.5; }
  .score { --c: var(--accent); width: 46px; height: 46px; border-radius: 50%; display: grid; place-items: center; background: conic-gradient(var(--c) calc(var(--p) * 1%), var(--line) 0); position: relative; }
  .score::before { content: ''; position: absolute; inset: 4px; border-radius: 50%; background: oklch(0.14 0.01 var(--hue)); }
  .score b { position: relative; font-size: 0.85rem; }
  .tags { display: flex; flex-wrap: wrap; gap: var(--s2); }
  .tags .chip { cursor: default; }
  .tags .chip.soft { background: transparent; border-style: dashed; color: var(--dim); }
  .desc { max-width: 74ch; line-height: 1.65; color: var(--dim); margin: 0; display: -webkit-box; -webkit-line-clamp: 5; line-clamp: 5; -webkit-box-orient: vertical; overflow: hidden; }
  .desc.open { -webkit-line-clamp: unset; line-clamp: unset; display: block; }
  .more { justify-self: start; padding-left: 0; }
  .match { display: inline-flex; align-items: baseline; gap: 5px; padding: 3px 10px; border-radius: 99px; background: color-mix(in oklch, var(--accent) 22%, transparent); border: 1px solid color-mix(in oklch, var(--accent) 55%, transparent); font-size: 0.82rem; cursor: help; }
  .match b { font-size: 1rem; }
  .air { display: inline-flex; gap: var(--s6); padding: var(--s3) var(--s4); justify-self: start; flex-wrap: wrap; }
  .air > div { display: grid; gap: 2px; }
  .air strong { font-size: 1.05rem; }
  .rate { display: inline-flex; gap: var(--s5); align-items: center; padding: var(--s2) var(--s3); }
  .acts { display: flex; flex-wrap: wrap; gap: var(--s3); align-items: center; }
  .extra { margin-top: var(--s6); }
  .extra h2 { font-size: 1rem; font-weight: 600; margin-bottom: var(--s3); }
  .rel { display: grid; grid-template-columns: repeat(auto-fill, minmax(280px, 1fr)); gap: var(--s2); }
  .relc { all: unset; box-sizing: border-box; cursor: pointer; display: flex; gap: var(--s3); align-items: center; padding: var(--s2); border-radius: var(--radius); border: 1px solid var(--line); background: var(--panel); transition: border-color 0.18s, transform 0.2s var(--ease); }
  .relc:hover { border-color: var(--accent); transform: translateY(-2px); }
  .relc img { width: 44px; aspect-ratio: 2/3; object-fit: cover; border-radius: calc(var(--radius) - 2px); flex: none; }
  .rt { display: grid; gap: 2px; font-size: 0.9rem; line-height: 1.3; }
  .shelf { display: grid; grid-auto-flow: column; grid-auto-columns: var(--tile); gap: var(--s3); overflow-x: auto; padding: 2px 2px var(--s3); }
  .prog { display: inline-flex; gap: var(--s4); align-items: center; padding: var(--s2) var(--s3); }
  .num { display: grid; min-width: 11rem; }
  .num strong { font-size: 1.1rem; letter-spacing: 0.04em; }
  .head { display: flex; align-items: center; gap: var(--s3); margin-bottom: var(--s3); }
  .head h2 { font-size: 1rem; font-weight: 600; margin-right: auto; }
  .find { display: flex; gap: var(--s3); padding: var(--s3); flex-wrap: wrap; }
  .find .field:nth-child(2) { flex: 1; min-width: 180px; }
  .pad { padding: var(--s3) 0; }
  .results { display: grid; grid-template-columns: repeat(auto-fill, minmax(260px, 1fr)); gap: var(--s2); margin-top: var(--s3); }
  .res { all: unset; box-sizing: border-box; display: flex; gap: var(--s3); align-items: center; padding: var(--s2); border-radius: var(--radius); border: 1px solid var(--line); background: var(--panel); cursor: pointer; }
  .res:hover { border-color: var(--accent); }
  .res:focus-visible { outline: 2px solid var(--accent); }
  .res img, .ph { width: 44px; aspect-ratio: 2/3; object-fit: cover; border-radius: calc(var(--radius) - 2px); background: var(--panel-2); flex: none; }
  .res span:last-child { font-size: 0.88rem; line-height: 1.3; }
</style>
