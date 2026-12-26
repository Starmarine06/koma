// Backup and update-check calls, plus the browser-side settings that travel with a backup.
import { invoke } from '@tauri-apps/api/core'

export interface BackupFile { name: string; bytes: number; modified: number; safety: boolean }
export interface Counts {
  settings: number; local: number; repos: number; extensions: number; links: number
  progress: number; watch: number; films: number; diary: number; lists: number
}
export interface Preview { created: number; app_version: string; counts: Counts }
export interface Restored { local: Record<string, string>; counts: Counts; safety: string }
export interface Latest { version: string; url: string }
export interface UpdateStatus { enabled: boolean; current: string; latest: Latest | null; newer: boolean }

// Cached copies that are rebuilt on their own, so they stay out of a backup.
const CACHES = new Set(['koma.feed', 'koma.cardinfo', 'koma.streams'])
// lists a merge combines; each reader drops the duplicates itself
const LISTS = new Set(['koma.history', 'koma.activity', 'koma.hidden'])
const isLocalSetting = (k: string) => k.startsWith('koma.') && !CACHES.has(k)

/// Every browser-side setting Koma keeps, read from local storage.
export function localEntries(): Record<string, string> {
  const out: Record<string, string> = {}
  for (let i = 0; i < localStorage.length; i++) {
    const k = localStorage.key(i)
    if (k && isLocalSetting(k)) out[k] = localStorage.getItem(k) ?? ''
  }
  return out
}

/// Writes a restored set of browser-side settings. Replace clears the ones Koma has now first.
export function applyLocal(entries: Record<string, string>, replace: boolean) {
  if (replace) for (const k of Object.keys(localEntries())) localStorage.removeItem(k)
  for (const [k, v] of Object.entries(entries)) {
    if (!isLocalSetting(k)) continue
    // a merge keeps what is here, adding missing settings and history entries
    const here = replace ? null : localStorage.getItem(k)
    if (here === null) localStorage.setItem(k, v)
    else if (LISTS.has(k)) {
      try { localStorage.setItem(k, JSON.stringify([...JSON.parse(here), ...JSON.parse(v)])) } catch { /* keep what is here */ }
    }
  }
}

export const backupList = () => invoke<BackupFile[]>('backup_list')
export const backupExport = () => invoke<BackupFile>('backup_export', { local: localEntries() })
export const backupPreview = (name: string) => invoke<Preview>('backup_preview', { name })
export const backupRestore = (name: string, mode: 'merge' | 'replace') =>
  invoke<Restored>('backup_restore', { name, mode, localNow: localEntries() })
export const backupOpenFolder = () => invoke<void>('backup_open_folder')
export const backupRestart = () => invoke<void>('backup_restart')
export const updateStatus = () => invoke<UpdateStatus>('update_status')
export const openExternal = (url: string) => invoke('plugin:opener|open_url', { url })

export function bytesText(n: number): string {
  if (n < 1024) return `${n} B`
  if (n < 1024 * 1024) return `${Math.round(n / 1024)} KB`
  return `${(n / 1024 / 1024).toFixed(1)} MB`
}

/// A short line about what a backup holds, for the preview.
export function countsText(c: Counts): string {
  const parts: [number, string][] = [
    [c.settings + c.local, 'settings'], [c.repos, 'source repos'], [c.extensions, 'sources'],
    [c.links, 'source links'], [c.progress, 'resume points'], [c.watch, 'watch entries'],
    [c.films, 'films'], [c.diary, 'diary entries'], [c.lists, 'lists'],
  ]
  return parts.filter(([n]) => n > 0).map(([n, label]) => `${n} ${label}`).join(', ') || 'nothing in it'
}
