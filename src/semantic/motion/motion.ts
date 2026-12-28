// Plays the motions of a page while it is scrolled. An element says with `data-motion` which ones
// it has; `src/motion` says what they do.
import { useEffect } from 'react'
import { between, forWidth, progressOf, sceneOf, whileScrolling } from './scroll'

type Look = Record<string, string | number>
/** A place, see `progressOf`, or one from each of these widths of the window on. */
type At = number | Record<number, number>
/** From where on something is so. */
type Stops<T> = [at: At, value: T][]

export interface Motion {
  /** The `data-scene` that it is measured from; `page` counts pixels; without one, the element. */
  scene?: string
  /** The look at rest, where the styles of the element do not say it. */
  from?: Look
  /** The element changes over to each look when the page gets there, and back again. */
  steps?: Stops<Look>
  /** The looks of the steps, where each element says with `data-motion-at` when it takes them. */
  looks?: Look[]
  /** The look follows the scrolling: a share of the way to the look of `to`, or a look. */
  scrub?: Stops<number | Look>
  to?: Look
  /** Milliseconds that a step takes. */
  duration?: number
  /** Where the first step is taken back, when that is not where it is taken. */
  back?: At
  /** A step that is taken stays. */
  once?: boolean
}

/** One motion for every window, or one from each of these widths on. `null`: none. */
export type Motions = Record<string, Motion | Record<number, Motion | null>>

const placeOf = (at: At) => (typeof at === 'number' ? at : (forWidth(at) ?? Infinity))
const isMotion = (one: Motion | Record<number, Motion | null>): one is Motion => ['steps', 'looks', 'scrub'].some((kind) => kind in one)
const kebab = (name: string) => (name.startsWith('--') ? name : name.replace(/[A-Z]/g, (letter) => `-${letter.toLowerCase()}`))

type Player = { update: (first: boolean) => void; stop: () => void }

/** How an element looks now, as far as another look says something about it. */
function restOf(element: HTMLElement, looks: Look[], from: Look = {}): Look {
  const now = getComputedStyle(element)
  const names = looks.flatMap((look) => Object.keys(look))
  return Object.fromEntries(names.map((name) => [name, from[name] ?? now.getPropertyValue(kebab(name)).trim()]))
}

/** Changes over to the look of the last step that was reached. */
function stepper(element: HTMLElement, motion: Motion, steps: Stops<Look>): Player {
  const scene = sceneOf(element, motion.scene)
  const delay = Number(element.dataset.motionDelay ?? 0)
  const places = steps.map(([at]) => placeOf(at))
  const back = placeOf(motion.back ?? places[0])
  const rest = restOf(element, steps.map(([, look]) => look), motion.from)
  let step = -1
  let running: Animation[] = []
  const update = (first: boolean) => {
    const progress = progressOf(scene)
    let next = places.filter((at) => progress >= at).length
    if (motion.once) next = Math.max(next, step)
    if (next === 0 && step > 0 && progress >= back) next = 1
    if (next === step) return
    const isStill = first || matchMedia('(prefers-reduced-motion: reduce)').matches
    const animation = element.animate([next ? steps[next - 1][1] : rest], {
      duration: isStill ? 0 : (motion.duration ?? 0),
      delay: isStill || next < step ? 0 : delay,
      easing: 'ease-out',
      fill: 'forwards',
    })
    // What came before is over as soon as this one is.
    const before = running
    running = [...before, animation]
    animation.finished.then(() => before.forEach((one) => one.cancel())).catch(() => {})
    step = next
  }
  return { update, stop: () => running.forEach((one) => one.cancel()) }
}

/** Follows the scrolling. */
function scrubber(element: HTMLElement, motion: Motion, stops: Stops<number | Look>): Player {
  const scene = sceneOf(element, motion.scene)
  const { to = {} } = motion
  const first = stops[0][1]
  const names = Object.keys(typeof first === 'number' ? to : first)
  const written = names.map((name) => element.style.getPropertyValue(kebab(name)))
  const rest = restOf(element, [typeof first === 'number' ? to : first], motion.from)
  const looks = stops.map(([at, value]): [number, Look] => [
    placeOf(at),
    typeof value !== 'number' ? value : Object.fromEntries(names.map((name) => [name, between(rest[name], to[name], value)])),
  ])
  const update = () => {
    const progress = progressOf(scene)
    const next = looks.findIndex(([at]) => at > progress)
    const [from, look] = looks[Math.max(0, (next < 0 ? looks.length : next) - 1)]
    const [at, target] = next > 0 ? looks[next] : [from, look]
    const share = at > from ? (progress - from) / (at - from) : 0
    for (const name of names) element.style.setProperty(kebab(name), between(look[name], target[name], share))
  }
  const stop = () => names.forEach((name, i) => element.style.setProperty(kebab(name), written[i]))
  return { update, stop }
}

function play(motions: Motions): () => void {
  const players = new Map<Element, Player[]>()
  let width = innerWidth
  const find = () => {
    for (const [element, own] of players)
      if (!element.isConnected || width !== innerWidth) {
        for (const player of own) player.stop()
        players.delete(element)
      }
    width = innerWidth
    const fresh: Player[] = []
    for (const element of document.querySelectorAll<HTMLElement>('[data-motion]')) {
      if (players.has(element)) continue
      const own: Player[] = []
      for (const name of element.dataset.motion?.split(' ') ?? []) {
        const known = motions[name]
        const motion = known && (isMotion(known) ? known : forWidth(known))
        const places = element.dataset.motionAt?.split(' ').map(Number) ?? []
        const steps = motion?.steps ?? motion?.looks?.slice(0, places.length).map((look, i): [number, Look] => [places[i], look])
        if (motion && steps?.length) own.push(stepper(element, motion, steps))
        if (motion?.scrub) own.push(scrubber(element, motion, motion.scrub))
      }
      players.set(element, own)
      fresh.push(...own)
    }
    for (const player of fresh) player.update(true)
  }
  const update = () => {
    if (width !== innerWidth) return find()
    for (const own of players.values()) for (const player of own) player.update(false)
  }
  find()
  const stopScrolling = whileScrolling(update)
  // What a control shows may have motions too.
  const added = new MutationObserver(find)
  added.observe(document.body, { subtree: true, childList: true })
  return () => {
    stopScrolling()
    added.disconnect()
    for (const own of players.values()) for (const player of own) player.stop()
  }
}

/** Plays the motions of the page that is shown. */
export function useMotion(motions: Motions) {
  useEffect(() => play(motions), [motions])
}
