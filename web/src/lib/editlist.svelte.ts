import type { Media } from './api'
import { session } from './session.svelte'
import { toast } from './toast.svelte'
import { LIST_NOT_READY } from './listgate'

/** The title whose list entry is being edited. */
export const editing = $state<{ media: Media | null; total: number | null }>({ media: null, total: null })

export function openEditList(m: Media, total: number | null = null) {
  if (!session.user) { toast('Sign in to AniList to edit your list.', 'info', 3500); return }
  // the form is filled from your list, so opening it before the list loads would show (and save) blanks
  if (!session.listsReady) { toast(LIST_NOT_READY, 'info', 5000); return }
  editing.media = m
  editing.total = total
}
export const closeEditList = () => { editing.media = null }
