/**
 * Panels that come in and go out with a movement. React takes an element away
 * at once: `ComeAndGo` keeps it for the time of its way out.
 */
import {
  Children, cloneElement, isValidElement, useEffect, useLayoutEffect, useReducer, useRef,
  type HTMLAttributes, type Key, type ReactElement, type ReactNode,
} from 'react'

export const EASE_OUT = 'cubic-bezier(0, 0, 0.58, 1)'
export const EASE_IN_OUT = 'cubic-bezier(0.42, 0, 0.58, 1)'

/** The curve of a spring (mass 1) let go for `ms`, as a CSS easing. */
export function spring(stiffness: number, damping: number, ms: number): string {
  const decay = damping / 2
  const turn = Math.sqrt(stiffness - decay * decay)   // it swings: damping² < 4 × stiffness
  const at = (t: number) =>
    1 - Math.exp(-decay * t) * (Math.cos(turn * t) + (decay / turn) * Math.sin(turn * t))
  const points = Array.from({ length: 40 }, (_, i) => at((i / 40) * (ms / 1000)).toFixed(4))
  return `linear(${points.join(', ')}, 1)`
}

interface MovingProps extends HTMLAttributes<HTMLDivElement> {
  /** What it comes from, and goes to unless `to` says otherwise. */
  from: Keyframe
  to?: Keyframe
  ms: number
  easing?: string
  /** Set by ComeAndGo. */
  leaving?: boolean
}

export function Moving({ from, to = from, ms, easing = EASE_OUT, leaving = false, ...rest }: MovingProps) {
  const box = useRef<HTMLDivElement>(null)
  const wayOut = useRef<Animation>()
  // The layout effect runs before the first picture. jsdom has no `animate`.
  useLayoutEffect(() => {
    box.current?.animate?.([{ ...from, offset: 0 }], { duration: ms, easing })
  }, [])   // eslint-disable-line react-hooks/exhaustive-deps
  useLayoutEffect(() => {
    if (leaving) wayOut.current = box.current?.animate?.([{ ...to, offset: 1 }], { duration: ms, easing, fill: 'forwards' })
    else wayOut.current?.reverse()                    // called back while it left
  }, [leaving])   // eslint-disable-line react-hooks/exhaustive-deps
  return <div ref={box} {...rest} />
}

/**
 * Its children are `Moving`, each with a key. `oneAtATime`: the next one comes
 * when the last is gone.
 */
export function ComeAndGo({ children, oneAtATime = false }: { children: ReactNode; oneAtATime?: boolean }) {
  const [, redraw] = useReducer((n: number) => n + 1, 0)
  const drawn = useRef<ReactElement<MovingProps>[]>([])
  const timers = useRef(new Map<Key, ReturnType<typeof setTimeout>>())

  const present = Children.toArray(children).filter(isValidElement) as ReactElement<MovingProps>[]
  const keys = new Set(present.map(child => child.key))
  const leaving = drawn.current.filter(child => !keys.has(child.key))
  let now = present
  if (leaving.length && oneAtATime) now = leaving
  else if (leaving.length) {
    now = [...present]
    // At the place it had.
    drawn.current.forEach((child, i) => { if (!keys.has(child.key)) now.splice(i, 0, child) })
  }

  useEffect(() => {
    drawn.current = now
    for (const child of now) {
      const key = child.key!
      if (keys.has(key)) {
        clearTimeout(timers.current.get(key))
        timers.current.delete(key)
      } else if (!timers.current.has(key)) {
        timers.current.set(key, setTimeout(() => {
          timers.current.delete(key)
          drawn.current = drawn.current.filter(other => other.key !== key)
          redraw()
        }, child.props.ms))
      }
    }
  })
  useEffect(() => () => {
    timers.current.forEach(clearTimeout)
    timers.current.clear()
  }, [])

  return <>{now.map(child => keys.has(child.key) ? child : cloneElement(child, { leaving: true }))}</>
}
