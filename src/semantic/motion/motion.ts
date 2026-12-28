// Plays the motions of a page while it is scrolled. An element says with `data-motion` which ones
// it has; `src/motion` says what they do.
import { useEffect } from 'react'
import { between, forWidth, isAtEnd, progressIn, whenAdded, whileScrolling } from './scroll'

type Look = Record<string, string | number>
/** A place, see `progressIn`, or one from each of these widths of the window on. */
type At = number | Record<number, number>
/** From where on something is so. */
type Stops<T> = [at: At, value: T][]

export interface Motion {
  /** The `data-scene` that it is measured from, or another place, see `progressIn`. */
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
  /** Before the first place of `scrub` the look is what another motion of the element says. */
  goesOn?: boolean
  /** Milliseconds that a step takes. */
  duration?: number
  /** Where the first step is taken back, when that is not where it is taken. `up`: anywhere. */
  back?: At | 'up'
  /** A step that is taken stays. */
  once?: boolean
  /** The animation goes on when it is over: hovering changes nothing of the look any more. */
  holds?: boolean
}

/** One motion for every window, or one from each of these widths on. `null`: none. */
export type Motions = Record<string, Motion | Record<number, Motion | null>>

const placeOf = (at: At) => (typeof at === 'number' ? at : (forWidth(at) ?? Infinity))
const isMotion = (one: Motion | Record<number, Motion | null>): one is Motion => ['steps', 'looks', 'scrub'].some((kind) => kind in one)
const camel = (name: string) => (name.startsWith('--') ? name : name.replace(/-([a-z])/g, (_, letter: string) => letter.toUpperCase()))
const kebab = (name: string) => (name.startsWith('--') ? name : name.replace(/[A-Z]/g, (letter) => `-${letter.toLowerCase()}`))

interface Player {
  /** What to do now, if anything. `isFirst`: the page just opened. `isUp`: it was scrolled up. */
  update: (isFirst: boolean, isUp: boolean) => (() => void) | undefined
  stop: () => void
  /** The step that was taken last. */
  step?: number
}

const sheet = typeof document === 'undefined' ? undefined : new CSSStyleSheet()
const looks = new Map<string, string>()

/**
 * The name of a look for `data-look`. It is a rule like those of the classes: more than the look at
 * rest, less than what hovering changes. `isStrong`: more than a class of `recipes.css`, too.
 */
function nameOf(look: Look, isStrong: boolean): string {
  const values = Object.entries(look).map(([name, value]) => `${kebab(name)}: ${value}`)
  const css = isStrong ? `{ ${values.join('; ')} }` : `{ ${values.join('; ')}; }`
  const known = looks.get(css)
  if (known || !sheet) return known ?? ''
  if (!looks.size) document.adoptedStyleSheets.push(sheet)
  const name = `look-${looks.size + 1}`
  looks.set(css, name)
  const rule = `[data-look~='${name}'] ${css}`
  sheet.insertRule(isStrong ? rule : `@layer utilities { ${rule} }`, sheet.cssRules.length)
  return name
}

/** Runs something that changes elements at once, without their transitions. */
function atOnce(elements: HTMLElement[], change: () => void) {
  const before = elements.map((element) => element.style.transition)
  for (const element of elements) element.style.transition = 'none'
  change()
  for (const element of elements) void getComputedStyle(element).opacity
  for (const [i, element] of elements.entries()) element.style.transition = before[i]
}

/**
 * Changes over to the look of the last step that was reached. `taken`: one that stays. `changed` is
 * told when it is done: then the page may be shorter or longer.
 */
function stepper(element: HTMLElement, motion: Motion, steps: Stops<Look>, taken: number, changed: () => void): Player {
  const progress = progressIn(element, motion.scene)
  const delay = Number(element.dataset.motionDelay ?? 0)
  const places = steps.map(([at]) => placeOf(at))
  const back = motion.back === 'up' ? Infinity : motion.back === undefined ? places[0] : placeOf(motion.back)
  const properties = [...new Set(steps.flatMap(([, look]) => Object.keys(look)))].map(kebab)
  // What the markup itself says would be more than any rule.
  const written = properties.map((name) => element.style.getPropertyValue(name))
  let name = ''
  let isStrong = false
  let running: Animation | undefined
  const now = getComputedStyle(element)
  const valuesNow = () => Object.fromEntries(properties.map((name) => [camel(name), now.getPropertyValue(name)]))
  const show = (look?: Look) => {
    const others = (element.dataset.look ?? '').split(' ').filter((one) => one && one !== name)
    name = look ? nameOf(look, isStrong) : ''
    const all = name ? [...others, name] : others
    if (all.length) element.dataset.look = all.join(' ')
    else delete element.dataset.look
    for (const [i, property] of properties.entries())
      if (look) element.style.removeProperty(property)
      else if (written[i]) element.style.setProperty(property, written[i])
  }
  // Nothing of a look shows where a recipe says something else.
  const rest = valuesNow()
  show(steps[steps.length - 1][1])
  const shown = valuesNow()
  isStrong = Object.keys(rest).every((name) => rest[name] === shown[name])
  show()
  const player: Player = {
    step: -1,
    update(isFirst, isUp) {
      const { step = -1 } = player
      const at = progress()
      const isEnd = isAtEnd() && (scrollY > 0 || motion.scene !== 'page')
      let next = isEnd ? places.length : places.filter((place) => at >= place).length
      if (motion.once) next = Math.max(next, step, taken)
      else if (next === 0 && step > 0 && at >= back) next = 1
      // At the end nothing is left to scroll that would show it again.
      else if (next === 1 && isUp && at < back && (motion.back === 'up' || !isEnd)) next = 0
      if (next === step) return undefined
      player.step = next
      return () => {
        const from = valuesNow()
        running?.cancel()
        let to = from
        atOnce([element], () => {
          show(next ? steps[next - 1][1] : motion.from)
          to = valuesNow()
        })
        const isAtOnce = isFirst || !motion.duration || matchMedia('(prefers-reduced-motion: reduce)').matches
        if (isAtOnce && !(motion.holds && next)) return
        running = element.animate([from, to], {
          duration: isAtOnce ? 0 : motion.duration,
          delay: isAtOnce || next < step ? 0 : delay,
          easing: 'ease-out',
          fill: motion.holds ? 'both' : 'backwards',
        })
        running.onfinish = changed
      }
    },
    stop() {
      running?.cancel()
      show()
    },
  }
  return player
}

/** Follows the scrolling. */
function scrubber(element: HTMLElement, motion: Motion, stops: Stops<number | Look>): Player {
  const progress = progressIn(element, motion.scene)
  const { to = {} } = motion
  const first = stops[0][1]
  const names = Object.keys(typeof first === 'number' ? to : first)
  const written = names.map((name) => element.style.getPropertyValue(kebab(name)))
  const now = getComputedStyle(element)
  const restOf = (name: string) => motion.from?.[name] ?? now.getPropertyValue(kebab(name)).trim()
  const rest = Object.fromEntries(names.map((name) => [name, restOf(name)]))
  const looks = stops.map(([at, value]): [number, Look] => [
    placeOf(at),
    typeof value !== 'number' ? value : Object.fromEntries(names.map((name) => [name, between(rest[name], to[name], value)])),
  ])
  let isOn = !motion.goesOn
  const update = () => {
    const place = progress()
    if (motion.goesOn && place < looks[0][0]) {
      if (!isOn) return undefined
      isOn = false
      return stop
    }
    isOn = true
    const next = looks.findIndex(([at]) => at > place)
    const [from, look] = looks[Math.max(0, (next < 0 ? looks.length : next) - 1)]
    const [at, target] = next > 0 ? looks[next] : [from, look]
    const share = at > from ? (place - from) / (at - from) : 0
    return () => {
      for (const name of names) element.style.setProperty(kebab(name), between(look[name], target[name], share))
    }
  }
  const stop = () => names.forEach((name, i) => element.style.setProperty(kebab(name), written[i]))
  return { update, stop }
}

function play(motions: Motions): () => void {
  const players = new Map<HTMLElement, Map<string, Player>>()
  let width = innerWidth
  let last = scrollY
  // Until it is scrolled, a page looks as after scrolling up.
  let isUp = true
  const playersOf = (element: HTMLElement, before?: Map<string, Player>) => {
    const own = new Map<string, Player>()
    for (const name of element.dataset.motion?.split(' ') ?? []) {
      const known = motions[name]
      const motion = known && (isMotion(known) ? known : forWidth(known))
      const places = element.dataset.motionAt?.split(' ').map(Number) ?? []
      const steps = motion?.steps ?? motion?.looks?.slice(0, places.length).map((look, i): [number, Look] => [places[i], look])
      if (motion && steps?.length) own.set(name, stepper(element, motion, steps, before?.get(name)?.step ?? 0, update))
      else if (motion?.scrub) own.set(name, scrubber(element, motion, motion.scrub))
    }
    // What follows the scrolling goes over the steps before it.
    const isStep = ([, player]: [string, Player]) => player.step !== undefined
    return new Map([...own].sort((a, b) => Number(isStep(b)) - Number(isStep(a))))
  }
  // Measuring comes first, so that the page is laid out once.
  const updateAll = (elements: Iterable<HTMLElement>, isFirst: boolean) => {
    const own = [...elements].flatMap((element) => [...(players.get(element)?.values() ?? [])])
    for (const change of own.map((player) => player.update(isFirst, isUp))) change?.()
  }
  const find = () => {
    const before = new Map(players)
    for (const [element, own] of before)
      if (!element.isConnected || width !== innerWidth) {
        for (const player of own.values()) player.stop()
        players.delete(element)
      }
    width = innerWidth
    const all = [...document.querySelectorAll<HTMLElement>('[data-motion]')].filter((element) => !players.has(element))
    atOnce(all, () => {
      for (const element of all) players.set(element, playersOf(element, before.get(element)))
      updateAll(all, true)
    })
  }
  function update() {
    if (width !== innerWidth) find()
    if (Math.abs(scrollY - last) > 1) {
      isUp = scrollY < last
      last = scrollY
    }
    updateAll(players.keys(), false)
  }
  const stopFinding = whenAdded(find)
  const stopScrolling = whileScrolling(update)
  return () => {
    stopScrolling()
    stopFinding()
    for (const own of players.values()) for (const player of own.values()) player.stop()
  }
}

/** Plays the motions of the page that is shown. */
export function useMotion(motions: Motions) {
  useEffect(() => play(motions), [motions])
}
