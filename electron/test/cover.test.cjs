/**
 * electron/interface/cover.js: the launch cover's window. Electron is a double; no
 * window is drawn and the timers are manual.
 */
const assert = require('node:assert/strict')
const { test } = require('node:test')
const { createCover, register, FADE_MS, GROUND, KEEP_MS, SAFETY_MS } = require('../interface/cover.js')

function rig(platform = 'win32') {
  const windows = []
  const timers = []
  class Window {
    constructor(options) {
      this.options = options; this.calls = []; this.events = {}; this.sent = []; windows.push(this)
      this.webContents = {
        send: (ch, d) => this.sent.push([ch, d]),
        once: (ev, fn) => { this.events[`wc:${ev}`] = fn },
        on: (ev, fn) => { this.events[`wc:${ev}`] = fn },
      }
    }
    setIgnoreMouseEvents() { this.calls.push('clickThrough') }
    setAlwaysOnTop(_on, level) { this.calls.push(`top:${level}`) }
    setBounds(b) { this.bounds = b }
    setBackgroundColor(c) { this.background = c }
    loadURL(url) { this.url = url }
    showInactive() { this.calls.push('showInactive') }
    hide() { this.calls.push('hide') }
    moveTop() { this.calls.push('moveTop') }
    on(ev, fn) { this.events[ev] = fn }
    close() { this.calls.push('close'); this.events.closed?.() }
    destroy() { this.calls.push('destroy') }
    loaded() { this.events['wc:did-finish-load']?.() }
    failed(code = -102, isMainFrame = true) { this.events['wc:did-fail-load']?.({}, code, '', '', isMainFrame) }
    died() { this.events['wc:render-process-gone']?.({}, { reason: 'oom' }) }
  }
  const setTimer = (fn, ms) => { const t = { fn, ms, done: false }; timers.push(t); return t }
  const clearTimer = (t) => { if (t) t.done = true }
  const fire = (ms) => timers.filter((t) => !t.done && t.ms === ms).forEach((t) => { t.done = true; t.fn() })
  const cover = createCover({ BrowserWindow: Window, bounds: () => ({ x: 0, y: 0, width: 3840, height: 2160 }),
                              pageUrl: 'http://127.0.0.1:8765/cover', preload: '/p.js', platform, setTimer, clearTimer })
  return { cover, windows, timers, fire }
}

const sent = (w) => w.sent.map(([ch]) => ch)

// spec 09 R27
// spec 05 R52
test('warmed ahead, hidden, so a launch does not wait for the page to load', () => {
  const { cover, windows } = rig()
  cover.warm()
  const [w] = windows
  assert.equal(w.options.show, false)
  assert.equal(w.options.focusable, false)
  assert.equal(w.options.webPreferences.backgroundThrottling, false)
  assert.equal(w.url, 'http://127.0.0.1:8765/cover')
  assert.ok(!w.calls.includes('showInactive'))
  w.loaded()
  cover.show({ system_id: 'rpcs3', game_key: 'Uncharted 2.sh', timeout_s: 240 })
  assert.equal(windows.length, 1, 'the warm window, not a new one')
  assert.deepEqual(w.sent[0], ['cover:game', { system: 'rpcs3', rom: 'Uncharted 2.sh' }])
  assert.ok(w.calls.includes('top:screen-saver'), 'above a fullscreen emulator')
  assert.ok(w.calls.includes('showInactive'))
  assert.equal(w.bounds.width, 3840, 'follows the display, not 1080p')
  // Click-through, the pointer over it is the emulator's own arrow.
  assert.ok(!w.calls.includes('clickThrough'), 'the page hides the pointer only if it has the mouse')
})

// spec 09 R27
test('a launch before the page has loaded sends the game once it has', () => {
  const { cover, windows } = rig()
  cover.show({ system_id: 'switch', game_key: 'MK8.nsp' })
  const [w] = windows
  assert.deepEqual(w.sent, [])
  w.loaded()
  assert.deepEqual(w.sent, [['cover:game', { system: 'switch', rom: 'MK8.nsp' }]])
})

// spec 09 R27
test('hiding fades the page, then parks the window for the next launch', () => {
  const { cover, windows, fire } = rig()
  cover.warm(); windows[0].loaded()
  cover.show({ system_id: 'rpcs3', game_key: 'G' })
  cover.hide()
  assert.deepEqual(sent(windows[0]), ['cover:game', 'cover:leave'])
  fire(FADE_MS)
  assert.deepEqual(sent(windows[0]), ['cover:game', 'cover:leave', 'cover:reset'])
  assert.ok(windows[0].calls.includes('hide'))
  assert.ok(!windows[0].calls.includes('close'), 'kept for the next launch')
  assert.equal(cover.isOpen(), false)
})

// spec 09 R27
test('a lost signal still takes the cover down after the ceiling', () => {
  const { cover, windows, timers } = rig()
  cover.show({ system_id: 'switch', game_key: 'MK8.nsp', timeout_s: 180 })
  const safety = timers.find((t) => t.ms === 180 * 1000 + SAFETY_MS)
  assert.ok(safety, 'safety timer from the backend ceiling')
  safety.fn()
  assert.ok(windows[0].calls.includes('hide'))
  assert.equal(cover.isOpen(), false)
})

// spec 09 R30
test('over an emulator whose own window is topmost, and only while it is up', () => {
  const { cover, windows, fire } = rig()
  cover.show({ system_id: 'a', game_key: 'A' })
  windows[0].calls.length = 0
  fire(KEEP_MS)
  fire(KEEP_MS)
  assert.deepEqual(windows[0].calls, ['moveTop', 'moveTop'])
  cover.close()
  fire(KEEP_MS)
  assert.deepEqual(windows[0].calls, ['moveTop', 'moveTop', 'hide'], 'moveTop shows a hidden window')
})

// spec 09 R30
test('black once there is nothing under it to show, when the art is still on its way', () => {
  const { cover, windows, fire } = rig()
  cover.show({ system_id: 'a', game_key: 'A' })
  const [w] = windows
  assert.notEqual(w.background, GROUND, 'the launch ceremony shows until then')
  cover.fill()
  assert.equal(w.background, GROUND)
  cover.hide()
  assert.equal(w.background, '#00000000', 'the page fades out on the game')
  cover.fill()
  assert.equal(w.background, '#00000000', 'not on its way out')
  fire(FADE_MS)
  cover.show({ system_id: 'b', game_key: 'B' })
  cover.fill()
  cover.close()
  assert.equal(w.background, '#00000000', 'ready for the next ceremony')
})

// spec 09 R27
test('a second launch reuses the window with the new game', () => {
  const { cover, windows } = rig()
  cover.warm(); windows[0].loaded()
  cover.show({ system_id: 'a', game_key: 'A' })
  cover.show({ system_id: 'b', game_key: 'B' })
  assert.equal(windows.length, 1)
  assert.deepEqual(sent(windows[0]), ['cover:game', 'cover:reset', 'cover:game'])
  assert.deepEqual(windows[0].sent[2][1], { system: 'b', rom: 'B' })
})

// spec 09 R28
test('a page that failed to load (backend restarting) is made again at the launch', () => {
  const { cover, windows } = rig()
  cover.warm()
  windows[0].failed()              // ERR_CONNECTION_REFUSED
  assert.ok(windows[0].calls.includes('destroy'))
  cover.show({ system_id: 'rpcs3', game_key: 'G' })
  assert.equal(windows.length, 2, 'a fresh window, not the dead page')
  windows[1].loaded()
  assert.deepEqual(windows[1].sent, [['cover:game', { system: 'rpcs3', rom: 'G' }]])
})

// spec 09 R28
test('a page that died is made again at the launch, and not under a later one', () => {
  const { cover, windows } = rig()
  cover.warm(); windows[0].loaded()
  windows[0].died()
  assert.ok(windows[0].calls.includes('destroy'))
  cover.show({ system_id: 'a', game_key: 'A' })
  windows[1].loaded()
  assert.deepEqual(windows[1].sent, [['cover:game', { system: 'a', rom: 'A' }]])
  windows[0].died()                // its own end, told late
  assert.equal(cover.window(), windows[1])
  assert.equal(cover.isOpen(), true)
  windows[1].died()
  assert.equal(cover.isOpen(), false, 'nothing is left up over the game')
})

// spec 09 R28
test('a superseded load is not a failure, nor is a frame of the page', () => {
  const { cover, windows } = rig()
  cover.warm()
  windows[0].failed(-3)
  windows[0].failed(-102, false)
  assert.ok(!windows[0].calls.includes('destroy'))
  assert.equal(cover.window(), windows[0])
})

// spec 09 R28
test('a window that was closed is made again on the next launch', () => {
  const { cover, windows } = rig()
  cover.warm()
  windows[0].close()
  cover.show({ system_id: 'rpcs3', game_key: 'G' })
  assert.equal(windows.length, 2)
  assert.ok(windows[1].calls.includes('showInactive'))
})

// spec 09 R29
test('the interface coming back takes it down, and a later window does not cover it', () => {
  const ipc = new Map()
  const appEvents = {}
  const windows = []
  class Window {
    constructor() { this.calls = []; windows.push(this); this.webContents = { send: () => {}, once: () => {}, on: () => {} } }
    setAlwaysOnTop() {} setBounds() {} loadURL() {} showInactive() {} on() {}
    setBackgroundColor(c) { this.background = c }
    hide() { this.calls.push('hide') }
    moveTop() { this.calls.push('moveTop') }
    close() { this.calls.push('close') }
  }
  register({ app: { on: (ev, fn) => { appEvents[ev] = fn } },
             ipcMain: { on: (k, fn) => ipc.set(k, fn) }, BrowserWindow: Window,
             bounds: () => ({ x: 0, y: 0, width: 1920, height: 1080 }), pageUrl: '/cover', preload: '', platform: 'win32' })
  ipc.get('cover:show')({}, { game_key: 'G' })
  let shown
  const alert = { once: (ev, fn) => { if (ev === 'show') shown = fn } }
  appEvents['browser-window-created']({}, alert)
  shown()
  assert.deepEqual(windows[0].calls, ['moveTop', 'moveTop'])
  ipc.get('cover:fill')()
  assert.equal(windows[0].background, GROUND)
  ipc.get('shell:session-screen')({}, { owned: true })
  assert.ok(!windows[0].calls.includes('hide'), 'a game taking the screen keeps the cover')
  ipc.get('shell:session-screen')({}, { owned: false })
  shown()
  assert.deepEqual(windows[0].calls, ['moveTop', 'moveTop', 'hide'], 'moveTop shows a hidden window')
  ipc.get('cover:show')({}, { system_id: 'steam' })
  ipc.get('shell:session-screen')({}, { owned: true })
  assert.equal(windows[0].background, GROUND, 'an app has no ceremony whose end says so')
  ipc.get('shell:session-screen')({}, { owned: false })
})

test('Linux: the mouse goes through it, and the window manager alone keeps it on top', () => {
  const { cover, windows, timers } = rig('linux')
  cover.show({ system_id: 'psp' })
  assert.ok(windows[0].calls.includes('clickThrough'))
  assert.equal(windows[0].options.roundedCorners, false)
  assert.deepEqual(timers.filter(({ ms }) => ms === KEEP_MS), [])
})
