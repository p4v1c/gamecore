/**
 * The bridge the interface sees, and the pointer it does not.
 *
 * `preload.js` runs in a VM with Electron's renderer modules and the DOM
 * replaced by doubles.
 */
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const vm = require('node:vm')
const { test } = require('node:test')

const PRELOAD = path.join(__dirname, '../interface/preload.js')

function rig({ argv = [] } = {}) {
  let exposed = null
  const sent = [], zooms = [], heard = new Map()
  const listeners = new Map()
  const classes = new Set()
  const timers = new Map()
  let serial = 0
  const on = (name, fn) => listeners.set(name, fn)
  const context = vm.createContext({
    require: (id) => {
      assert.equal(id, 'electron')
      return {
        contextBridge: { exposeInMainWorld: (_, api) => { exposed = api } },
        ipcRenderer: { send: (...a) => sent.push(a), on: (channel, fn) => heard.set(channel, fn),
          removeListener: (channel) => heard.delete(channel) },
        webFrame: { setZoomFactor: (factor) => zooms.push(factor) },
      }
    },
    process: { argv },
    window: { addEventListener: on },
    document: {
      createElement: () => ({}),
      head: { appendChild: () => {} },
      documentElement: { classList: {
        add: (c) => classes.add(c), remove: (c) => classes.delete(c) } },
    },
    setTimeout: (fn, ms) => { const id = ++serial; timers.set(id, { fn, ms }); return id },
    clearTimeout: (id) => timers.delete(id),
  })
  vm.runInContext(fs.readFileSync(PRELOAD, 'utf8'), context, { filename: PRELOAD })
  return { exposed, sent, zooms, heard, listeners, classes, timers }
}

test('the names the pages know, and no other', () => {
  // frontend/src/types/gamecore.d.ts; docs/architecture/shell.md says what each does.
  assert.deepEqual(Object.keys(rig().exposed).sort(), ['appMode', 'batteryToast', 'bootBackground', 'bootReady', 'controllerToast',
    'coverFill', 'coverHide', 'coverShow', 'onCoverGame', 'onCoverLeave', 'onCoverReset', 'onOverlayShow', 'onResume', 'overlayFocus',
    'overlayShow', 'overlayStop', 'quit', 'reboot', 'sessionScreen', 'setUiScale', 'shutdown', 'storageToast', 'wakeWindow'])
})

test('a page stops listening when it asks to, and only a usable zoom passes', () => {
  const { exposed, heard, zooms } = rig()
  const games = []
  const stop = exposed.onCoverGame((game) => games.push(game))
  heard.get('cover:game')({}, { system: 'psp' })
  stop()
  assert.deepEqual([games, heard.size], [[{ system: 'psp' }], 0])
  for (const factor of [0.1, 3, NaN, '1.5', 'x']) exposed.setUiScale(factor)
  assert.deepEqual(zooms, [1.5])
})

// spec 09 R10
test('the page is given the colour the window has', () => {
  assert.equal(rig({ argv: ['--gamecore-boot-bg=#F4F2ED'] }).exposed.bootBackground, '#F4F2ED')
  assert.equal(rig().exposed.bootBackground, null)
})

test('the interface knows whether it is a console or a program on a PC', () => {
  assert.equal(rig().exposed.appMode, false)
  assert.equal(rig({ argv: ['--gamecore-app'] }).exposed.appMode, true)
})

/** The page loaded, and a mouse reported at each of `places` in turn. */
function mouse(r, ...places) {
  if (!r.classes.size) r.listeners.get('DOMContentLoaded')()
  for (const [screenX, screenY] of places) r.listeners.get('mousemove')({ screenX, screenY })
}

// spec 09 R25
test('the pointer is hidden from the first frame, and shown while the mouse moves', () => {
  const r = rig()
  mouse(r)
  assert.ok(r.classes.has('gc-cursor-idle'), 'a kiosk boots with a pointer in the middle of the TV')
  mouse(r, [10, 10], [11, 10])
  assert.ok(!r.classes.has('gc-cursor-idle'))
  const [idle] = [...r.timers.values()]
  assert.equal(idle.ms, 5000)
  idle.fn()
  assert.ok(r.classes.has('gc-cursor-idle'))
})

// spec 09 R25
test('a window that appears under a still pointer does not show it', () => {
  // Windows sends a move for it: every return from a game drew the arrow for 5 s.
  const r = rig()
  mouse(r, [960, 540], [960, 540], [960, 540])
  assert.ok(r.classes.has('gc-cursor-idle'))
  assert.equal(r.timers.size, 0)
})

// spec 09 R25
test('each move restarts the idle wait instead of stacking timers', () => {
  const r = rig()
  mouse(r, [10, 10], [11, 10], [12, 10])
  assert.equal(r.timers.size, 1)
})
