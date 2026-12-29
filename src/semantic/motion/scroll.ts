// Where a page is scrolled to, seen from one of its scenes.

/** Where an element starts in the page, whatever its transforms do to it. */
function topOf(element: Element): number {
  let top = 0
  for (let at: Element | null = element; at instanceof HTMLElement; at = at.offsetParent) top += at.offsetTop
  return top
}

const rangeOf = () => document.documentElement.scrollHeight - innerHeight

/** Can the page be scrolled no further? */
export const isAtEnd = () => scrollY >= rangeOf() - 1

/**
 * How far a scene has come: 0 when its top reaches the top of the window, -1 when it is still a
 * window below. The scene is the `data-scene` around an element that goes by the name, or the
 * element itself. For `page` it is the pixels that the page is scrolled, for `whole-page` the
 * share of all that it can be.
 */
export function progressIn(element: Element, name?: string): () => number {
  if (name === 'page') return () => scrollY
  if (name === 'whole-page') return () => scrollY / Math.max(1, rangeOf())
  const scene = (name && element.closest(`[data-scene="${name}"]`)) || element
  return () => (scrollY - topOf(scene)) / innerHeight
}

/** Calls `find` now and whenever something is added to the page, such as what a control shows. */
export function whenAdded(find: () => void): () => void {
  find()
  const added = new MutationObserver(find)
  added.observe(document.body, { subtree: true, childList: true })
  return () => added.disconnect()
}

/** Calls `update` with the time of the frame whenever the page is scrolled or gets another size. Returns how to stop. */
export function whileScrolling(update: (time: number) => void): () => void {
  let frame = 0
  const soon = () => {
    frame ||= requestAnimationFrame((time) => {
      frame = 0
      update(time)
    })
  }
  const sizes = new ResizeObserver(soon)
  sizes.observe(document.body)
  addEventListener('scroll', soon, { passive: true })
  addEventListener('resize', soon)
  return () => {
    cancelAnimationFrame(frame)
    sizes.disconnect()
    removeEventListener('scroll', soon)
    removeEventListener('resize', soon)
  }
}

/** What is meant for a window as wide as this one: each entry says from which width on. */
export function forWidth<T>(sizes: Record<number, T>): T | undefined {
  const widths = Object.keys(sizes).map(Number).sort((a, b) => b - a)
  const width = widths.find((from) => from <= innerWidth)
  return width === undefined ? undefined : sizes[width]
}

/** A value between two others that are written alike, such as `0px 12px` and `0px 0px`. */
export function between(from: string | number, to: string | number, share: number): string {
  const number = /-?\d*\.?\d+(?:e[-+]?\d+)?/g
  const targets = String(to).match(number) ?? []
  const [a, b] = [String(from), String(to)]
  if (a.replace(number, '#') !== b.replace(number, '#')) return share < 1 ? a : b
  let at = 0
  return a.replace(number, (start) => {
    const end = Number(targets[at++])
    return String(+(Number(start) + (end - Number(start)) * share).toFixed(4))
  })
}
