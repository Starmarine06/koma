/** Calls `more` when the element comes within 900px of the scroll area's end. The windowed lists use it to draw the next batch. */
export function near(node: HTMLElement, more: () => void) {
  const io = new IntersectionObserver((e) => { if (e[0].isIntersecting) more() }, { rootMargin: '900px' })
  io.observe(node)
  return { destroy: () => io.disconnect() }
}
