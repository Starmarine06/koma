import { convertFileSrc, invoke } from '@tauri-apps/api/core'

export type Route = 'kimg' | 'klocal' | 'ktrans' | 'kstream'

/** Set on Linux, where media comes from a server on 127.0.0.1. Empty where the custom protocols work. */
let base = ''

export async function initMedia() {
  base = (await invoke<string | null>('media_base').catch(() => null)) ?? ''
}

export function media(path: string, route: Route): string {
  return base ? `${base}/${route}/${encodeURIComponent(path)}` : convertFileSrc(path, route)
}

/** Whether an address already goes through Koma's `route`. */
export function isMedia(url: string, route: Route): boolean {
  return url.startsWith(media('', route))
}
