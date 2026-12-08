<script lang="ts">
  import * as api from './api'
  import Icon from './Icon.svelte'
  import Stars from './Stars.svelte'
  let { film, onopen }: { film: Pick<api.FilmTile, 'imdb' | 'title' | 'year' | 'poster' | 'kind'> & Partial<api.FilmTile>; onopen: () => void } = $props()
  let loaded = $state(false)
</script>

<button class="tile" onclick={onopen} title="{film.title}{film.year ? ` (${film.year})` : ''}">
  <span class="art" class:ready={loaded}>
    {#if film.poster}<img src={api.img(film.poster)} alt="" loading="lazy" decoding="async" onload={() => (loaded = true)} onerror={() => (loaded = true)} />{/if}
    <span class="marks">
      {#if film.liked}<span class="m like" title="Liked"><Icon name="heart" size={12} /></span>{/if}
      {#if film.watchlist}<span class="m" title="On your watchlist"><Icon name="bookmark" size={12} /></span>{/if}
      {#if film.watched}<span class="m seen" title="Watched"><Icon name="check" size={12} /></span>{/if}
    </span>
    {#if film.kind === 'series'}<span class="kind legend">Series</span>{/if}
  </span>
  <span class="name">{film.title}</span>
  <span class="sub dim">
    {film.year ?? ''}
    {#if film.rating}<Stars value={film.rating} size={11} />{/if}
  </span>
</button>

<style>
  .tile { all: unset; box-sizing: border-box; cursor: pointer; display: flex; flex-direction: column; gap: 4px; padding: 12px; border-radius: var(--card); background: color-mix(in oklch, var(--panel) 55%, transparent); transition: background 0.2s, transform 0.28s var(--ease), box-shadow 0.28s; content-visibility: auto; contain-intrinsic-size: 300px 240px; }
  .art { position: relative; display: block; aspect-ratio: 2 / 3; border-radius: calc(var(--radius) - 2px); overflow: hidden; background: var(--panel-2); box-shadow: 0 8px 20px oklch(0 0 0 / 0.35); }
  .art:not(.ready) { background: var(--panel-2); } /* a still placeholder: hundreds of animated ones made scrolling stutter */
  .tile:hover { background: var(--panel-2); transform: translateY(-4px); box-shadow: 0 14px 30px oklch(0 0 0 / 0.35); }
  .tile:focus-visible { outline: 2px solid var(--accent); outline-offset: 3px; border-radius: var(--radius); }
  img { display: block; width: 100%; height: 100%; object-fit: cover; }
  .marks { position: absolute; top: 6px; left: 6px; display: flex; gap: 4px; }
  .m { width: 1.35rem; height: 1.35rem; display: grid; place-items: center; border-radius: 99px; background: oklch(0.12 0.01 var(--hue) / 0.78); color: #fff; }
  .m.like { color: oklch(0.72 0.17 20); }
  .m.seen { background: var(--accent); color: var(--on-accent); }
  .kind { position: absolute; right: 6px; bottom: 6px; padding: 1px 6px; font-size: 0.64rem; border-radius: 99px; background: oklch(0.12 0.01 var(--hue) / 0.78); color: #fff; }
  .name { font-size: 0.9rem; font-weight: 700; line-height: 1.3; margin-top: var(--s1); display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; }
  .sub { font-size: 0.74rem; display: flex; gap: var(--s2); align-items: center; min-height: 1.1em; }
</style>
