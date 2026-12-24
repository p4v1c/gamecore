/**
 * Screens that are not needed to start: their script is loaded when the box has
 * nothing else to do, or when the screen is opened before that.
 */
import { useEffect, useState, type ComponentType } from 'react'

const waiting: (() => Promise<unknown>)[] = []

export function onDemand<P extends object>(load: () => Promise<ComponentType<P>>): ComponentType<P> {
  let Screen: ComponentType<P> | undefined
  const ready = async () => { Screen ??= await load() }
  waiting.push(ready)
  return function OnDemand(props: P) {
    const [, redraw] = useState(0)
    const [failure, setFailure] = useState<Error>()
    useEffect(() => {
      if (Screen) return
      let live = true
      ready().then(() => { if (live) redraw(1) }, error => { if (live) setFailure(error) })
      return () => { live = false }
    }, [])
    // Thrown while drawing, so that the ErrorBoundary above answers.
    if (failure) throw failure
    return Screen ? <Screen {...props} /> : null
  }
}

/** Loads what is left, one at a time. A failure says itself when its screen is opened. */
export async function loadTheRest(): Promise<void> {
  for (let next = waiting.shift(); next; next = waiting.shift()) await next().catch(() => {})
}
