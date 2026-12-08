<script lang="ts">
  import SourceView from './SourceView.svelte'
  import { data } from './data.svelte'
  import type { Kind } from './api'

  let { s }: { s: { id: string; url: string; title: string; kind: Kind; image?: string | null } } = $props()
  const name = $derived(data.sources.find((x) => x.id === s.id)?.name ?? 'Source')
</script>

<div class="page">
  <p class="dim from legend">{name}</p>
  <SourceView sourceId={s.id} url={s.url} kind={s.kind} title={s.title} image={s.image ?? null} hero />
</div>

<style>
  .from { margin-bottom: var(--s3); }
</style>
