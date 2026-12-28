// Drawings whose shapes depend on the width of the window. The markup has the shapes of one width;
// `src/data` says what is different at the others.
import { useEffect } from 'react'
import { forWidth, whenAdded } from './scroll'

/** By shape, such as `path 3` for the third path of the drawing: its attributes. */
type Shapes = Record<string, Record<string, string>>
/** By the name in `data-shapes`, then by the width of the window from which on they are so. */
export type Drawings = Record<string, Record<string, Shapes>>

const isStyle = (name: string) => name.startsWith('stroke-') || name === 'fill-opacity'

/** Gives a shape these attributes. Returns the ones it had. */
function change(shape: SVGElement, attributes: Record<string, string>): Record<string, string> {
  const before: Record<string, string> = {}
  for (const [name, value] of Object.entries(attributes)) {
    before[name] = isStyle(name) ? shape.style.getPropertyValue(name) : (shape.getAttribute(name) ?? '')
    if (isStyle(name)) shape.style.setProperty(name, value)
    else if (value) shape.setAttribute(name, value)
    else shape.removeAttribute(name)
  }
  return before
}

/** The shape of a drawing that goes by a name. Those that `moving.ts` adds have none. */
export function shapeOf(drawing: SVGElement, name: string): SVGElement | undefined {
  const [tag, place] = name.split(' ')
  return place ? drawing.querySelectorAll<SVGElement>(`${tag}:not([data-added])`)[Number(place) - 1] : drawing
}

function fit(drawings: Drawings): () => void {
  let shown: Shapes[] = []
  let known: SVGElement[] = []
  let undo: (() => void)[] = []
  const reset = () => {
    for (const back of undo.reverse()) back()
    undo = []
  }
  const update = () => {
    const elements = [...document.querySelectorAll<SVGElement>('[data-shapes]')]
    const wanted = elements.map((element) => forWidth(drawings[element.dataset.shapes ?? ''] ?? {}) ?? {})
    if (wanted.length === shown.length && wanted.every((shapes, i) => shapes === shown[i] && elements[i] === known[i])) return
    reset()
    shown = wanted
    known = elements
    for (const [i, element] of elements.entries()) {
      for (const [name, attributes] of Object.entries(wanted[i])) {
        const shape = shapeOf(element, name)
        if (!shape) continue
        const before = change(shape, attributes)
        undo.push(() => change(shape, before))
      }
    }
  }
  const stopFinding = whenAdded(update)
  addEventListener('resize', update)
  return () => {
    stopFinding()
    removeEventListener('resize', update)
    reset()
  }
}

/** Gives the drawings of a page the shapes for the width of the window. */
export function useShapes(drawings: Drawings) {
  useEffect(() => fit(drawings), [drawings])
}
