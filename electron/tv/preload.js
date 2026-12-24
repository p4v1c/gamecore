'use strict'
// The pad as a TV remote. Loaded in every TV page; main.js ignores it for an app
// that reads the pad itself.
const { ipcRenderer } = require('electron')

const DELAY_MS = 450, REPEAT_MS = 110, STICK = 0.5
const GAP_MS = 1000           // no frame for that long: the session was suspended
const SETTLE_MS = 300         // the pad's state is late by a few frames then
const SELECT = 8
const REPEATS = new Set(['Up', 'Down', 'Left', 'Right'])
const held = new Map()        // key -> when it repeats next; null: down, but not pressed for this page
let last = -Infinity, since = 0

const send = (key, type) => ipcRenderer.send('tv:key', key, type)

function wanted(pads) {
  const keys = new Set()
  for (const pad of pads) {
    const on = (i) => pad.buttons[i]?.pressed
    const [x = 0, y = 0] = pad.axes
    if (on(12) || y < -STICK) keys.add('Up')
    if (on(13) || y > STICK) keys.add('Down')
    if (on(14) || x < -STICK) keys.add('Left')
    if (on(15) || x > STICK) keys.add('Right')
    if (on(0)) keys.add('Return')
    if (on(1)) keys.add('Escape')
    if (on(9)) keys.add('MediaPlayPause')
  }
  return keys
}

function tick(now) {
  requestAnimationFrame(tick)
  const pads = document.hasFocus()
    ? [...navigator.getGamepads()].filter((pad) => pad?.connected && pad.mapping === 'standard') : []
  // Not the page's presses: made before it opened or while it was suspended,
  // or with Select down (Start+Select is GameCore's).
  if (!document.hasFocus() || now - last > GAP_MS || pads.some((pad) => pad.buttons[SELECT]?.pressed)) since = now
  last = now
  const keys = wanted(pads)
  for (const [key, next] of held) {
    if (keys.has(key)) continue
    held.delete(key)
    if (next !== null) send(key, 'keyUp')
  }
  for (const key of keys) {
    const next = held.get(key)
    if (next === undefined) {
      const mine = now - since >= SETTLE_MS
      held.set(key, mine ? now + DELAY_MS : null)
      if (mine) send(key, 'keyDown')
    } else if (next !== null && REPEATS.has(key) && now >= next) {
      held.set(key, now + REPEAT_MS)
      send(key, 'keyDown')
    }
  }
}
requestAnimationFrame(tick)
