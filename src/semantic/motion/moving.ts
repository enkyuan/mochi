// Plays what goes on moving in the drawings of a page, whether somebody scrolls or not. A drawing
// says with `data-moving` which one it is; what its shapes do is in `public/drawings`.
import { useEffect } from 'react'
import { between, forWidth, isAtEnd, progressIn, whenAdded, whileScrolling } from './scroll'
import { shapeOf } from './shapes'

interface Part {
  /** A shape of the drawing, such as `path 3`, or one that is added to it. */
  shape?: string
  added?: { inside: string; tag: string; look: Record<string, string> }
  /** The attributes that change, and `style opacity` for a style. */
  names: string[]
  /** Milliseconds since the page was scrolled to where it begins, and the values there. */
  frames: [time: number, values: string[]][]
  /** From `from` on, the same happens again every so many milliseconds. */
  from: number
  every: number
}

export interface Moving {
  /** What the place is measured from, see `progressIn`. */
  scene: string
  /** From each of these widths of the window on: where the page is when it begins, and what it does. */
  sizes: Record<number, [at: number, file: string] | null>
}

const read = (shape: SVGElement, name: string) =>
  name.startsWith('style ') ? shape.style.getPropertyValue(name.slice(6)) : (shape.getAttribute(name) ?? '')

function write(shape: SVGElement, name: string, value: string) {
  if (name.startsWith('style ')) shape.style.setProperty(name.slice(6), value)
  else if (value) shape.setAttribute(name, value)
  else shape.removeAttribute(name)
}

function add(drawing: SVGElement, { inside, tag, look }: NonNullable<Part['added']>): SVGElement | undefined {
  const around = shapeOf(drawing, inside)
  if (!around) return undefined
  const shape = document.createElementNS('http://www.w3.org/2000/svg', tag) as SVGElement
  shape.dataset.added = ''
  for (const [name, value] of Object.entries(look)) shape.setAttribute(name, value)
  return around.appendChild(shape)
}

/** Moves one shape to where it is after so many milliseconds. */
function mover(shape: SVGElement, { names, frames, from, every }: Part): (time: number) => void {
  let now: string[] = []
  return (time) => {
    const at = time < from + every ? time : from + ((time - from) % every)
    const after = frames.findIndex(([start]) => start > at)
    const [start, values] = frames[Math.max(0, (after < 0 ? frames.length : after) - 1)]
    const [end, targets] = after > 0 ? frames[after] : [start, values]
    const share = end > start ? (at - start) / (end - start) : 0
    const next = values.map((value, i) => between(value, targets[i], share))
    for (const [i, name] of names.entries()) if (next[i] !== now[i]) write(shape, name, next[i])
    now = next
  }
}

function play(drawing: SVGElement, { scene, sizes }: Moving): () => void {
  const progress = progressIn(drawing, scene)
  let source: string | undefined
  let movers: ((time: number) => void)[] = []
  let undo: (() => void)[] = []
  let [hasBegun, isInSight] = [false, false]
  // `last`: since when time goes by that `time` does not know of yet.
  let [time, last, frame] = [0, 0, 0]
  const step = (now: number) => {
    time += last ? now - last : 0
    last = now
    for (const move of movers) move(time)
    frame = requestAnimationFrame(step)
  }
  const goOn = () => {
    const goes = hasBegun && isInSight && movers.length > 0
    if (goes === frame > 0) return
    cancelAnimationFrame(frame)
    if (!goes) last = 0
    frame = goes ? requestAnimationFrame(step) : 0
  }
  const reset = () => {
    for (const back of undo.reverse()) back()
    undo = []
    movers = []
    goOn()
  }
  const load = async (file: string) => {
    const parts = (await (await fetch(file)).json()) as Part[]
    if (source !== file) return
    const known = parts.map(({ shape }) => (shape ? shapeOf(drawing, shape) : undefined))
    for (const [i, part] of parts.entries()) {
      const shape = known[i] ?? (part.added && add(drawing, part.added))
      if (!shape) continue
      const before = part.names.map((name) => read(shape, name))
      undo.push(part.added ? () => shape.remove() : () => part.names.forEach((name, n) => write(shape, name, before[n])))
      movers.push(mover(shape, part))
    }
    for (const move of movers) move(time)
    goOn()
  }
  const update = (now: number) => {
    const [at, file] = forWidth(sizes) ?? []
    if (file !== source) {
      source = file
      reset()
      if (file) void load(file).catch(() => {})
    }
    if (at !== undefined && !hasBegun && (progress() >= at || isAtEnd())) {
      hasBegun = true
      last = now
    }
    goOn()
  }
  const sight = new IntersectionObserver(([{ isIntersecting }]) => {
    isInSight = isIntersecting
    goOn()
  })
  sight.observe(drawing)
  update(performance.now())
  const stopScrolling = whileScrolling(update)
  return () => {
    stopScrolling()
    sight.disconnect()
    source = undefined
    reset()
  }
}

/** Plays the drawings of the page that is shown, unless somebody asked for less motion. */
export function useMoving(drawings: Record<string, Moving>) {
  useEffect(() => {
    if (matchMedia('(prefers-reduced-motion: reduce)').matches) return undefined
    const played = new Map<SVGElement, () => void>()
    const stopFinding = whenAdded(() => {
      for (const [drawing, stop] of played) if (!drawing.isConnected && played.delete(drawing)) stop()
      for (const drawing of document.querySelectorAll<SVGElement>('svg[data-moving]')) {
        const moving = drawings[drawing.dataset.moving ?? '']
        if (moving && !played.has(drawing)) played.set(drawing, play(drawing, moving))
      }
    })
    return () => {
      stopFinding()
      for (const stop of played.values()) stop()
    }
  }, [drawings])
}
