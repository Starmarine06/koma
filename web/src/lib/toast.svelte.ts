export const toasts = $state<{ id: number; msg: string; kind: 'info' | 'error' | 'ok' }[]>([])
let n = 0
export function dismissToast(id: number) {
  const i = toasts.findIndex((t) => t.id === id)
  if (i >= 0) toasts.splice(i, 1)
}
export function toast(msg: string, kind: 'info' | 'error' | 'ok' = 'info', ms = 4200) {
  const id = ++n
  toasts.push({ id, msg, kind })
  setTimeout(() => {
    const i = toasts.findIndex((t) => t.id === id)
    if (i >= 0) toasts.splice(i, 1)
  }, ms)
}
