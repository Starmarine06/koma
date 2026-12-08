/**
 * Two-finger swipe on a touchpad: sideways to go back, the other way to go forward.
 * The page follows the fingers while they move (`move`), slides away once the swipe is far enough, and springs back
 * when they lift early (`release`). A swipe that starts over something that scrolls sideways (a shelf of posters)
 * scrolls that instead, and the rest of that gesture's momentum is ignored.
 */
export const GO = 110 // how far one swipe has to travel
let lastAt = 0
let sum = 0
let blocked = false
let fired = false
let timer: number | undefined

export interface Swipe {
  canBack(): boolean
  canForward(): boolean
  back(): void
  forward(): void
  /** px the page should be pulled: positive to the right (going back), negative to the left (going forward) */
  move(dx: number): void
  release(): void
}

function scrollsSideways(from: EventTarget | null): boolean {
  for (let el = from as HTMLElement | null; el && el !== document.body; el = el.parentElement) {
    if (el.scrollWidth <= el.clientWidth + 1) continue
    const ox = getComputedStyle(el).overflowX
    if (ox === 'auto' || ox === 'scroll') return true
  }
  return false
}

export function swipe(e: WheelEvent, h: Swipe) {
  if (e.ctrlKey || Math.abs(e.deltaX) <= Math.abs(e.deltaY) * 1.4) return // mostly vertical, or a pinch zoom
  const now = performance.now()
  if (now - lastAt > 220) { sum = 0; fired = false; blocked = scrollsSideways(e.target) } // a new gesture
  lastAt = now
  if (blocked || fired) return
  sum += e.deltaX
  const back = sum < 0
  const can = back ? h.canBack() : h.canForward()
  // nowhere to go: only a small rubber-band tug
  const reach = can ? 1 : 0.18
  h.move(Math.max(-GO * 1.6, Math.min(GO * 1.6, -sum)) * reach)
  clearTimeout(timer)
  timer = window.setTimeout(() => { if (!fired) h.release() }, 150)
  if (can && Math.abs(sum) >= GO) {
    fired = true
    clearTimeout(timer)
    if (back) h.back()
    else h.forward()
  }
}
