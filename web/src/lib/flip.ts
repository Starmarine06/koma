/** The poster the user just clicked, so the title page can fly it from the card into place instead of just cutting. */
interface Fly { id: number; src: string; rect: DOMRect; at: number }
let last: Fly | null = null

export const noMotion = () => document.documentElement.dataset.motion === 'off' || matchMedia('(prefers-reduced-motion: reduce)').matches

export function rememberPoster(id: number, art: Element | null | undefined) {
  const img = art?.querySelector('img')
  if (!img || !img.complete || !img.naturalWidth) { last = null; return } // nothing loaded to fly yet
  last = { id, src: img.currentSrc || img.src, rect: art!.getBoundingClientRect(), at: performance.now() }
}
/** Look without taking it: the page uses this to show the same picture straight away. */
export const peekPoster = (id: number) => (last && last.id === id && performance.now() - last.at < 2500 && !noMotion() ? last : null)
export function takePoster(id: number) {
  const f = peekPoster(id)
  last = null
  return f
}

/** Flies a copy of the poster from the card to where the page's poster sits. Resolves when it lands. */
export function flyPoster(f: Fly, to: DOMRect): { done: Promise<void>; cancel: () => void } {
  const el = document.createElement('img')
  el.src = f.src
  el.alt = ''
  Object.assign(el.style, {
    position: 'fixed', left: f.rect.left + 'px', top: f.rect.top + 'px', width: f.rect.width + 'px', height: f.rect.height + 'px',
    objectFit: 'cover', borderRadius: '8px', zIndex: '70', pointerEvents: 'none', transformOrigin: 'top left',
    boxShadow: '0 24px 60px rgba(0,0,0,.6)', willChange: 'transform',
  })
  document.body.append(el)
  const sx = to.width / f.rect.width
  const sy = to.height / f.rect.height
  const a = el.animate(
    [{ transform: 'none' }, { transform: `translate(${to.left - f.rect.left}px, ${to.top - f.rect.top}px) scale(${sx}, ${sy})` }],
    { duration: 600, easing: 'cubic-bezier(0.25, 0.85, 0.25, 1)', fill: 'forwards' },
  )
  const cancel = () => { a.cancel(); el.remove() }
  return { done: a.finished.then(() => el.remove(), () => el.remove()), cancel }
}
