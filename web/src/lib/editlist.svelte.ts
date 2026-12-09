import type { Media } from './api'
import { session } from './session.svelte'
import { toast } from './toast.svelte'

/** The title whose list entry is being edited. */
export const editing = $state<{ media: Media | null; total: number | null }>({ media: null, total: null })

export function openEditList(m: Media, total: number | null = null) {
  if (!session.user) { toast('Sign in to AniList to edit your list.', 'info', 3500); return }
  editing.media = m
  editing.total = total
}
export const closeEditList = () => { editing.media = null }
