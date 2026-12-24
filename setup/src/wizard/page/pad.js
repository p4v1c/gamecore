// The pad moves between the buttons of what is on top, as the arrow keys do.

/** Standard mapping: button, what it does. */
const BUTTONS = { 0: 'confirm', 1: 'back', 9: 'next', 12: 'up', 13: 'down', 14: 'left', 15: 'right' }
const KEYS = { ArrowUp: 'up', ArrowDown: 'down', ArrowLeft: 'left', ArrowRight: 'right', Escape: 'back' }
const MOVES = new Set(['up', 'down', 'left', 'right'])
// A stick at rest near one limit alone would walk by itself.
const PRESSED = 0.55
const RELEASED = 0.32
const FIRST_REPEAT_MS = 350
const REPEAT_MS = 110

const top = () => [...document.querySelectorAll('.over')].at(-1) ?? document
const targets = () => [...top().querySelectorAll('button:not(:disabled), input')].filter(one => one.offsetParent)

/** The nearest one that way. What is beside counts more than what is far to the side. */
export function nearest(from, all, way) {
  const across = way === 'left' || way === 'right'
  const sign = way === 'up' || way === 'left' ? -1 : 1
  let best = null
  let least = Infinity
  for (const one of all) {
    if (one.box === from) continue
    const [a, b] = [from, one.box]
    const along = across
      ? sign * ((b.left + b.right) - (a.left + a.right)) / 2
      : sign * ((b.top + b.bottom) - (a.top + a.bottom)) / 2
    if (along <= 1) continue
    const gap = across
      ? Math.max(0, b.top - a.bottom, a.top - b.bottom)
      : Math.max(0, b.left - a.right, a.left - b.right)
    // Not on the same line: left and right never jump to another one.
    if (across && gap > 0) continue
    const cost = along + gap * 3
    if (cost < least) [best, least] = [one, cost]
  }
  return best?.one ?? null
}

export function move(way) {
  const all = targets()
  const now = document.activeElement
  if (!all.includes(now)) return all[0]?.focus()
  const boxes = all.map(one => ({ one, box: one.getBoundingClientRect() }))
  const from = boxes.find(({ one }) => one === now).box
  const next = nearest(from, boxes, way)
  next?.focus()
  next?.scrollIntoView({ block: 'nearest' })
}

/** `act` is told `confirm`, `back` and `next`; moving is done here. */
export function listen(act) {
  const perform = what => (MOVES.has(what) ? move(what) : act(what))

  addEventListener('keydown', event => {
    const what = KEYS[event.key]
    const isTyping = event.target.matches?.('input') && (what === 'left' || what === 'right')
    if (!what || isTyping) return
    event.preventDefault()
    perform(what)
  })

  /** What is held: since when it may repeat. */
  const held = new Map()
  const look = now => {
    const wanted = new Set()
    for (const pad of navigator.getGamepads()) {
      if (!pad) continue
      for (const [index, what] of Object.entries(BUTTONS)) if (pad.buttons[index]?.pressed) wanted.add(what)
      const [x = 0, y = 0] = pad.axes
      const pushed = (value, what) => value > (held.has(what) ? RELEASED : PRESSED) && wanted.add(what)
      if (Math.abs(x) > Math.abs(y)) { pushed(x, 'right'); pushed(-x, 'left') } else { pushed(y, 'down'); pushed(-y, 'up') }
    }
    for (const what of held.keys()) if (!wanted.has(what)) held.delete(what)
    for (const what of wanted) {
      const due = held.get(what)
      if (due === undefined || (MOVES.has(what) && now >= due)) {
        held.set(what, now + (due === undefined ? FIRST_REPEAT_MS : REPEAT_MS))
        perform(what)
      }
    }
    requestAnimationFrame(look)
  }
  requestAnimationFrame(look)
}
