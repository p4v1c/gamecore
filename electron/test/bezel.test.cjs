/** interface/bezel.js: the window of a bezel. */
const assert = require('node:assert/strict')
const { test } = require('node:test')
const { register } = require('../interface/bezel.js')

function rig({ display = { x: 1920, y: 0, width: 2560, height: 1440 } } = {}) {
  const windows = [], ipc = {}, onScreen = {}, main = { shown: true, hide() { this.shown = false }, show() { this.shown = true } }
  const state = { owned: false, raised: 0 }
  class BrowserWindow {
    constructor(options) {
      Object.assign(this, { options, sent: [], shown: true })
      const page = this
      this.webContents = { isLoading: () => !page.loaded, once: (_event, fn) => { page.finish = () => { page.loaded = true; fn() } },
        send: (channel, data) => this.sent.push([channel, data]) }
      windows.push(this)
    }
    setIgnoreMouseEvents(ignored) { this.clickThrough = ignored }
    setAlwaysOnTop(_on, level) { this.level = level }
    setBounds(bounds) { this.bounds = bounds }
    loadURL(url) { this.url = url }
    on() {}
    showInactive() { this.shown = true }
    hide() { this.shown = false }
    destroy() { this.destroyed = true }
  }
  register({ app: { whenReady: async () => {} }, ipcMain: { on: (name, fn) => { ipc[name] = (data) => fn({}, data) } },
    screen: { on: (event, fn) => { onScreen[event] = fn } }, BrowserWindow, bounds: () => display, pageUrl: '/overlay', preload: '/p.js',
    getWindow: () => main, sessionOwnsScreen: () => state.owned, raiseCover: () => { state.raised += 1 } })
  return { ipc, windows, main, state, onScreen, display }
}

const PSP = { system_id: 'psp', rect: { x: 0, y: 0, w: 1920, h: 1080 }, asset: '/assets/overlays/psp.png', source: 'system' }

// spec 05 R74
test('a stop cancels a bezel whose page is still loading', () => {
  const { ipc, windows, main } = rig()
  ipc['overlay:show'](PSP)
  assert.equal(main.shown, false, 'the interface would be what the hole shows')
  ipc['overlay:stop']()
  windows[0].finish()
  assert.ok(windows[0].destroyed)
  assert.deepEqual(windows[0].sent, [])
})

test('the picture is sent once the page is there, and again to the same window', () => {
  const { ipc, windows } = rig()
  ipc['overlay:show'](PSP)
  assert.deepEqual(windows[0].sent, [])
  windows[0].finish()
  ipc['overlay:show']({ ...PSP, asset: 'other' })
  assert.deepEqual(windows[0].sent.map(([channel, { asset }]) => [channel, asset]),
    [['overlay:show', PSP.asset], ['overlay:show', 'other']])
  assert.equal(windows.length, 1)
})

// spec 05 R74
test('it covers the real display, wherever it is, and follows it', async () => {
  const { ipc, windows, onScreen, display } = rig()
  ipc['overlay:show'](PSP)
  const { x, y, width, height, fullscreen } = windows[0].options
  assert.deepEqual({ x, y, width, height }, { x: 1920, y: 0, width: 2560, height: 1440 })
  assert.ok(!fullscreen, 'no transparency there')
  assert.equal(windows[0].bounds, display, 'asked at the creation only, X11 makes it smaller')
  await null
  Object.assign(display, { x: 0, width: 3840, height: 2160 })
  onScreen['display-metrics-changed']()
  assert.equal(windows[0].bounds.width, 3840)
})

test('it takes neither the focus nor the mouse, and lies over a fullscreen game', () => {
  const { ipc, windows } = rig()
  ipc['overlay:show'](PSP)
  const [win] = windows
  assert.ok(win.options.transparent && !win.options.focusable && win.clickThrough && win.options.roundedCorners === false)
  assert.equal(win.level, 'screen-saver')
  assert.equal(win.options.webPreferences.partition, 'gamecore-overlay', "the interface's zoom would move the hole")
})

test('it hides with its game, and comes back under the cover', () => {
  const { ipc, windows, state } = rig()
  ipc['overlay:focus']({ active: false })
  ipc['overlay:show'](PSP)
  ipc['overlay:focus']({ active: false })
  assert.equal(windows[0].shown, false)
  ipc['overlay:focus']({ active: true })
  assert.ok(windows[0].shown)
  assert.equal(state.raised, 1)
})

// spec 05 R79
test('a page that comes back without a game takes the bezel of the one before down', () => {
  const { ipc, windows } = rig()
  ipc['overlay:show'](PSP)
  ipc['shell:session-screen']({ owned: true })
  assert.ok(!windows[0].destroyed)
  // The game ended while the page was away: it never hears the stop.
  ipc['shell:session-screen']({ owned: false })
  assert.ok(windows[0].destroyed)
})

// spec 05 R79
test('the interface comes back when the bezel leaves, not over a game', () => {
  for (const owned of [false, true]) {
    const { ipc, main, state } = rig()
    ipc['overlay:show'](PSP)
    state.owned = owned
    ipc['overlay:stop']()
    assert.equal(main.shown, !owned)
  }
})
