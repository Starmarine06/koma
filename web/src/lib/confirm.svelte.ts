/** One question at a time. Destructive buttons ask first through askConfirm, and ConfirmDialog shows it. */
export const confirmState = $state<{ open: boolean; message: string; ok: string; resolve: ((v: boolean) => void) | null }>({
  open: false, message: '', ok: 'Remove', resolve: null,
})

export function askConfirm(message: string, ok = 'Remove'): Promise<boolean> {
  // a second question replaces the first one, which counts as a no
  confirmState.resolve?.(false)
  return new Promise((resolve) => {
    confirmState.message = message
    confirmState.ok = ok
    confirmState.resolve = resolve
    confirmState.open = true
  })
}

export function answer(yes: boolean) {
  const r = confirmState.resolve
  confirmState.open = false
  confirmState.resolve = null
  r?.(yes)
}
