export type MenuItem = { label: string; run: () => void; hint?: string; disabled?: boolean } | 'sep'

/** The one open right-click menu. Cards and the player add their own items; anything else gets the page menu. */
export const ctx = $state<{ open: boolean; x: number; y: number; items: MenuItem[] }>({ open: false, x: 0, y: 0, items: [] })

/** Show a menu at the pointer and keep the browser's own from appearing. */
export function showMenu(e: MouseEvent, items: MenuItem[]) {
  e.preventDefault()
  e.stopPropagation()
  ctx.items = items
  ctx.x = e.clientX
  ctx.y = e.clientY
  ctx.open = true
}
export const closeMenu = () => { ctx.open = false }
