import * as api from './api'

export const data = $state({
  sources: [] as api.Installed[],
  downloads: [] as api.Download[],
  mpv: true,
  loaded: false,
})

export async function refreshSources() {
  try { data.sources = await api.extList() } catch { data.sources = [] }
}

export async function refreshDownloads() {
  try { data.downloads = await api.downloadList() } catch { /* keep last */ }
}

export const downloadFor = (mediaId: number, kind: api.Kind, chapter: string) =>
  data.downloads.find((d) => d.media_id === mediaId && d.kind === kind && d.chapter === chapter)

export async function boot() {
  await Promise.all([refreshSources(), refreshDownloads(), api.mpvAvailable().then((v) => (data.mpv = v)).catch(() => {})])
  data.loaded = true
}
