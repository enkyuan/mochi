// Draws the canvases of a page. A canvas says with `data-drawing` what it shows; the shapes are in
// `public/drawings`, one file for each size of the window.
import { useEffect } from 'react'
import { forWidth, progressOf, sceneOf, whileScrolling } from './scroll'

type Shape = {
  stroke?: string
  fill?: string
  alpha?: number
  width?: number
  cap?: CanvasLineCap
  closed?: boolean
  /** Points as x, y, x, y. */
  lines?: number[][]
  /** Circles as x, y, radius. */
  dots?: number[][]
}
/** Frames at places of the page, see `progressOf`; between two that are alike, the shapes move. */
type Drawing = { width: number; height: number; frames: { at: number; shapes: Shape[] }[] }

export interface Drawn {
  /** The `data-scene` around the canvas that its frames are measured from. */
  scene?: string
  /** A drawing or a picture, from each of these widths of the window on. */
  sizes: Record<number, string>
}

const mix = (a: number[], b: number[] | undefined, share: number) => a.map((n, i) => n + ((b?.[i] ?? n) - n) * share)
const isAlike = (a: Shape[], b: Shape[]) =>
  a.length === b.length &&
  a.every(({ lines = [], dots = [] }, i) => {
    const other = b[i]
    return (
      dots.length === (other.dots?.length ?? 0) &&
      lines.length === (other.lines?.length ?? 0) &&
      lines.every((line, l) => line.length === other.lines?.[l].length)
    )
  })

function paint(brush: CanvasRenderingContext2D, shape: Shape, next: Shape | undefined, share: number) {
  brush.beginPath()
  shape.lines?.forEach((line, i) => {
    const points = mix(line, next?.lines?.[i], share)
    brush.moveTo(points[0], points[1])
    for (let at = 2; at < points.length; at += 2) brush.lineTo(points[at], points[at + 1])
    if (shape.closed) brush.closePath()
  })
  shape.dots?.forEach((dot, i) => {
    const [x, y, radius] = mix(dot, next?.dots?.[i], share)
    brush.moveTo(x + radius, y)
    brush.arc(x, y, Math.max(0, radius), 0, 2 * Math.PI)
  })
  brush.globalAlpha = mix([shape.alpha ?? 1], [next?.alpha ?? shape.alpha ?? 1], share)[0]
  brush.lineCap = shape.cap ?? 'butt'
  if (shape.stroke) {
    brush.strokeStyle = shape.stroke
    brush.lineWidth = shape.width ?? 1
    brush.stroke()
  }
  if (shape.fill) {
    brush.fillStyle = shape.fill
    brush.fill()
  }
}

function draw(canvas: HTMLCanvasElement, { width, height, frames }: Drawing, progress: number) {
  const brush = canvas.getContext('2d')
  const [w, h] = [canvas.clientWidth, canvas.clientHeight]
  if (!brush || !w || !h || !frames.length) return
  const [wide, high] = [Math.round(w * devicePixelRatio), Math.round(h * devicePixelRatio)]
  if (canvas.width !== wide) canvas.width = wide
  if (canvas.height !== high) canvas.height = high
  const after = frames.findIndex(({ at }) => at > progress)
  const frame = frames[Math.max(0, (after < 0 ? frames.length : after) - 1)]
  const next = after > 0 && isAlike(frame.shapes, frames[after].shapes) ? frames[after] : undefined
  const share = next ? (progress - frame.at) / (next.at - frame.at) : 0
  brush.setTransform(wide / width, 0, 0, high / height, 0, 0)
  brush.clearRect(0, 0, width, height)
  frame.shapes.forEach((shape, i) => paint(brush, shape, next?.shapes[i], share))
}

/** Loads what a canvas shows and draws it, again whenever the page is scrolled. */
function show(canvas: HTMLCanvasElement, { scene, sizes }: Drawn): () => void {
  const place = sceneOf(canvas, scene)
  let source: string | undefined
  let drawing: Drawing | HTMLImageElement | undefined
  const redraw = () => {
    if (drawing instanceof HTMLImageElement) {
      const { naturalWidth: width, naturalHeight: height } = drawing
      if (canvas.width !== width) canvas.width = width
      if (canvas.height !== height) canvas.height = height
      canvas.getContext('2d')?.drawImage(drawing, 0, 0)
    } else if (drawing) draw(canvas, drawing, progressOf(place))
  }
  const load = async () => {
    const wanted = forWidth(sizes)
    if (wanted === source) return redraw()
    source = wanted
    drawing = undefined
    if (!wanted) return
    let loaded: Drawing | HTMLImageElement
    if (wanted.endsWith('.json')) loaded = (await (await fetch(wanted)).json()) as Drawing
    else {
      loaded = new Image()
      loaded.src = wanted
      await loaded.decode()
    }
    if (source !== wanted) return
    drawing = loaded
    redraw()
  }
  const update = () => void load().catch(() => {})
  update()
  return whileScrolling(update)
}

/** Draws the canvases of the page that is shown. */
export function useDrawings(drawings: Record<string, Drawn>) {
  useEffect(() => {
    const canvases = [...document.querySelectorAll<HTMLCanvasElement>('canvas[data-drawing]')]
    const stops = canvases.map((canvas) => {
      const drawn = drawings[canvas.dataset.drawing ?? '']
      return drawn ? show(canvas, drawn) : () => {}
    })
    return () => stops.forEach((stop) => stop())
  }, [drawings])
}
