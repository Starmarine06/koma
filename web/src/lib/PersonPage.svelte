<script lang="ts">
  import * as api from './api'
  import Label from './Label.svelte'
  import { openMedia } from './nav.svelte'
  import { playCard } from './playback.svelte'
  import { showMenu } from './ctxmenu.svelte'
  import { errText } from './util'
  import { toast } from './toast.svelte'

  let { kind, id, name }: { kind: api.PersonKind; id: number; name: string } = $props()
  let c = $state<api.Credits | null>(null)
  let error = $state('')
  let more = $state(false)
  let sort = $state<'popular' | 'new' | 'score'>('popular')

  $effect(() => {
    c = null
    error = ''
    api.personPage(kind, id).then((r) => (c = r)).catch((e) => (error = errText(e)))
  })

  // AniList writes descriptions with a little markup; show it as plain text
  const plain = (t: string) => t.replace(/~!.*?!~/gs, '').replace(/<br\s*\/?>/gi, '\n').replace(/<[^>]+>/g, '').replace(/__(.*?)__/g, '$1').replace(/\*\*(.*?)\*\*/g, '$1').trim()
  const works = $derived(!c ? [] : sort === 'popular' ? c.works : [...c.works].sort((a, b) => (sort === 'new' ? (b.year ?? 0) - (a.year ?? 0) : (b.score ?? 0) - (a.score ?? 0))))
  const link = $derived(`https://anilist.co/${kind}/${id}`)
  const copy = (t: string, what: string) => navigator.clipboard.writeText(t).then(() => toast(`Copied ${what}`, 'ok', 1800)).catch(() => toast('Couldn’t copy.', 'error'))
  const kindName = { staff: 'Staff', character: 'Character', studio: 'Studio' }
</script>

<div class="page">
  {#if error}
    <div class="empty panel"><h2>Couldn’t load {name}</h2><p class="err selectable">{error}</p></div>
  {:else if !c}
    <div class="head"><div class="skeleton" style="width: 180px; aspect-ratio: 2/3"></div><div class="skeleton" style="flex: 1; height: 9rem"></div></div>
  {:else}
    <div class="head">
      {#if c.image}<img class="pic" src={api.img(c.image)} alt="" />{/if}
      <div class="info" role="presentation" oncontextmenu={(e) => showMenu(e, [{ label: 'Copy name', run: () => copy(c!.name, 'name') }, { label: 'Copy AniList link', run: () => copy(link, 'link') }])}>
        <small class="legend dim">{kindName[kind]}</small>
        <h1 class="selectable">{c.name}</h1>
        {#if c.facts.length}
          <dl>{#each c.facts as [k, v]}<dt>{k}</dt><dd class="selectable">{v}</dd>{/each}</dl>
        {/if}
        {#if c.about}
          <p class="about selectable" class:open={more}>{plain(c.about)}</p>
          {#if plain(c.about).length > 320}<button class="btn ghost" onclick={() => (more = !more)}>{more ? 'Show less' : 'Read more'}</button>{/if}
        {/if}
      </div>
    </div>

    <section>
      <div class="bar">
        <h2 class="legend">{kind === 'studio' ? 'Productions' : 'Works'} <span class="dim">{c.works.length}</span></h2>
        <div class="sort" role="group" aria-label="Sort">
          {#each [['popular', 'Popular'], ['new', 'Newest'], ['score', 'Top rated']] as [v, l]}
            <button class="btn ghost" class:on={sort === v} aria-pressed={sort === v} onclick={() => (sort = v as typeof sort)}>{l}</button>
          {/each}
        </div>
      </div>
      {#if works.length}
        <div class="grid">
          {#each works as w (w.media.id)}
            <Label mid={w.media.id} mkind={w.media.kind} title={w.media.title} image={w.media.cover_url}
              caption={[w.role, w.year, w.score ? `${w.score}%` : null].filter(Boolean).join(' · ')}
              onopen={() => openMedia(w.media.id, w.media.kind)} onplay={() => playCard(w.media.id, w.media.kind, w.media.title, w.media.cover_url)} />
          {/each}
        </div>
      {:else}<p class="dim">Nothing credited yet.</p>{/if}
    </section>
  {/if}
</div>

<style>
  .page { padding: var(--s5) var(--s6) var(--s7); display: grid; gap: var(--s6); }
  .head { display: flex; gap: var(--s5); align-items: flex-start; }
  .pic { width: 180px; border-radius: var(--radius); box-shadow: 0 18px 44px oklch(0 0 0 / 0.5); flex: none; }
  .info { display: grid; gap: var(--s3); min-width: 0; }
  h1 { margin: 0; font-size: 2rem; letter-spacing: -0.02em; }
  dl { display: grid; grid-template-columns: auto 1fr; gap: 4px var(--s4); margin: 0; font-size: 0.9rem; }
  dt { color: var(--dim); }
  dd { margin: 0; }
  .about { margin: 0; line-height: 1.55; white-space: pre-line; display: -webkit-box; -webkit-line-clamp: 5; line-clamp: 5; -webkit-box-orient: vertical; overflow: hidden; max-width: 70ch; }
  .about.open { display: block; }
  .bar { display: flex; align-items: center; justify-content: space-between; gap: var(--s4); margin-bottom: var(--s3); flex-wrap: wrap; }
  h2 { margin: 0; font-size: 1.2rem; }
  .sort { display: flex; gap: var(--s1); }
  .sort .on { background: var(--panel-2); color: var(--text); }
  .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(var(--tile), 1fr)); gap: var(--s3); }
</style>
