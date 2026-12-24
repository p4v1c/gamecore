/**
 * electron/tv/: YouTube and Twitch as TV apps,
 * without Electron or a display. The pad, the clock and the window are the test's.
 */
const assert = require('node:assert/strict')
const { EventEmitter } = require('node:events')
const { readFileSync } = require('node:fs')
const path = require('node:path')
const { test } = require('node:test')
const vm = require('node:vm')

const TV = path.join(__dirname, '../tv')
const A = 0, B = 1, SELECT = 8, START = 9, UP = 12, RIGHT = 15
const run = (file, globals) => vm.runInNewContext(readFileSync(path.join(TV, file), 'utf8'), globals)

/** preload.js with a pad in hand; `sent` is what the page receives. */
function remote({ mapping = 'standard' } = {}) {
  const pad = { connected: true, mapping, axes: [0, 0], buttons: Array.from({ length: 17 }, () => ({ pressed: false })) }
  const sent = []
  let next, now = 0, focused = true
  run('preload.js', {
    navigator: { getGamepads: () => [null, pad] },
    document: { hasFocus: () => focused },
    requestAnimationFrame: (fn) => { next = fn },
    require: () => ({ ipcRenderer: { send: (_channel, key, type) => sent.push(`${key} ${type}`) } }),
  })
  const play = (ms) => { for (const end = now + ms; now < end;) next(now += 10) }
  const press = (button) => { pad.buttons[button].pressed = true; play(10) }
  const release = (button) => { pad.buttons[button].pressed = false; play(10) }
  return {
    pad, sent, play, press, release,
    tap: (button) => { press(button); play(50); release(button) },
    suspend: (ms) => { now += ms },
    focus: (value) => { focused = value },
  }
}

// spec 09 R84
test('A, B and Start are the remote\'s OK, back and pause', () => {
  const tv = remote()
  tv.play(1000)
  for (const button of [A, B, START]) tv.tap(button)
  assert.deepEqual(tv.sent, ['Return keyDown', 'Return keyUp', 'Escape keyDown', 'Escape keyUp',
    'MediaPlayPause keyDown', 'MediaPlayPause keyUp'])
})

// spec 09 R84
test('a direction held repeats, like a remote\'s; a button held does not', () => {
  const tv = remote()
  tv.play(1000)
  tv.press(UP)
  tv.play(440)
  assert.deepEqual(tv.sent, ['Up keyDown'])
  tv.play(20)
  assert.equal(tv.sent.length, 2)
  tv.play(110)
  assert.equal(tv.sent.length, 3)
  tv.release(UP)
  assert.equal(tv.sent.at(-1), 'Up keyUp')
  tv.sent.length = 0
  tv.press(A)
  tv.play(2000)
  assert.deepEqual(tv.sent, ['Return keyDown'])
})

// spec 09 R84
test('the left stick points, but not at rest', () => {
  const tv = remote()
  tv.play(1000)
  tv.pad.axes = [0.3, -0.3]
  tv.play(100)
  assert.deepEqual(tv.sent, [])
  tv.pad.axes = [0.9, 0.1]
  tv.play(100)
  assert.deepEqual(tv.sent, ['Right keyDown'])
})

// spec 09 R84
test('Start with Select is GameCore\'s chord, whichever is let go first', () => {
  const tv = remote()
  tv.play(1000)
  tv.press(SELECT)
  tv.press(START)
  tv.play(500)
  tv.release(SELECT)
  tv.play(500)
  tv.release(START)
  assert.deepEqual(tv.sent, [])
})

// spec 09 R84
test('what was already down when the app opens or comes back is not a press', () => {
  const tv = remote()
  tv.press(A)                    // the press that opened the tile
  tv.play(2000)
  tv.release(A)
  assert.deepEqual(tv.sent, [])
  tv.play(500)
  tv.suspend(2000)
  tv.play(50)                    // the pad's state arrives a few frames late
  tv.press(A)
  tv.play(1000)
  tv.release(A)
  assert.deepEqual(tv.sent, [])
  tv.tap(A)
  assert.deepEqual(tv.sent, ['Return keyDown', 'Return keyUp'])
})

// spec 09 R84
test('a page out of focus hears nothing, and lets go of what was down', () => {
  const tv = remote()
  tv.play(1000)
  tv.press(RIGHT)
  tv.focus(false)
  tv.play(1000)
  assert.deepEqual(tv.sent, ['Right keyDown', 'Right keyUp'])
  tv.focus(true)
  tv.play(1000)
  assert.equal(tv.sent.length, 2)
})

// spec 09 R84
test('a pad with an unknown layout is left alone', () => {
  const tv = remote({ mapping: '' })
  tv.play(1000)
  tv.tap(A)
  assert.deepEqual(tv.sent, [])
})

/** main.js with a fake Electron. */
function shell(flag, { online = true } = {}) {
  const seen = { exits: [], loaded: [], input: [], timers: [], online }
  const page = Object.assign(new EventEmitter(), {
    ipc: new EventEmitter(),
    setWindowOpenHandler: (fn) => { seen.newWindow = fn({ url: 'https://example.org/' }) },
    insertCSS: async () => {},
    sendInputEvent: (event) => seen.input.push(event),
    loadURL: async (url) => { seen.loaded.push(url) },
  })
  const app = Object.assign(new EventEmitter(), {
    userAgentFallback: 'Mozilla/5.0 (Windows NT 10.0) gamecore-electron/1.0.0 Chrome/126.0.0.0 Electron/31.7.7 Safari/537.36',
    commandLine: { appendSwitch() {} },
    exit: (code) => seen.exits.push(code), quit() {},
    getPath: () => '/appdata', setPath: (_name, dir) => { seen.profile = path.basename(dir) }, setName() {},
    whenReady: () => ({ then: (fn) => { seen.open = fn } }),
  })
  const web = Object.assign(new EventEmitter(), {
    setUserAgent: (ua) => { seen.userAgent = ua },
    setPermissionRequestHandler: (fn) => { seen.asked = fn }, setPermissionCheckHandler() {},
    flushStorageData: () => { seen.saved = true }, cookies: { flushStore: async () => {} },
    fetch: async () => { if (!seen.online) throw new Error('offline') },
    webRequest: { onBeforeRequest: () => { seen.guarded = true } },
  })
  class BrowserWindow extends EventEmitter { constructor(options) { super(); seen.window = options; this.webContents = page } }
  const electron = { app, BrowserWindow, session: { fromPartition: () => web },
    screen: Object.assign(new EventEmitter(), { getPrimaryDisplay: () => ({ bounds: { x: 0, y: 0, width: 1920, height: 1080 } }) }) }
  run('main.js', {
    process: { argv: ['GameCore.exe', flag] }, console: { error() {} }, __dirname: TV, encodeURIComponent,
    setInterval: (fn) => seen.timers.push(fn), setTimeout: (fn) => seen.timers.push(fn),
    require: (id) => (id === 'electron' ? electron : require(id.startsWith('.') ? path.join(TV, id) : id)),
  })
  return { ...seen, seen, page, app }
}

/** Would the window follow this address? */
const follows = (page, url, event = 'will-navigate') => {
  let stopped = false
  page.emit(event, { url, isMainFrame: true, preventDefault: () => { stopped = true } })
  return !stopped
}

// spec 09 R85
test('an app nobody declared ends at once', () => {
  for (const flag of ['--gamecore-tv=netflix', '--gamecore-tv=', '--gamecore-tv=constructor']) {
    const { exits, seen } = shell(flag)
    assert.deepEqual(exits, [2], flag)
    assert.equal(seen.open, undefined)
  }
})

// spec 09 R85
test('YouTube is asked for as a television, with a profile of its own, and gets keys', () => {
  const { seen, page } = shell('--gamecore-tv=youtube')
  seen.open()
  assert.deepEqual(seen.loaded, ['https://www.youtube.com/tv'])
  assert.match(seen.userAgent, /SMART-TV/)
  assert.equal(seen.profile, 'gamecore-youtube')
  assert.ok(seen.guarded, 'its pages do not reach this PC')
  let granted
  seen.asked(null, 'geolocation', (answer) => { granted = answer })
  assert.equal(granted, false, 'Electron grants all when nobody answers')
  assert.deepEqual([seen.window.width, seen.window.height, seen.window.fullscreen], [1920, 1080, true])
  page.ipc.emit('tv:key', {}, 'Return', 'keyDown')
  page.ipc.emit('tv:key', {}, 'F12', 'keyDown')
  assert.deepEqual(JSON.parse(JSON.stringify(seen.input)), [{ type: 'keyDown', keyCode: 'Return' }])
})

// spec 09 R85
test('Twitch reads the pad itself: no key is sent, and it sees an ordinary Chrome', () => {
  const { seen, page } = shell('--gamecore-tv=twitch')
  seen.open()
  assert.deepEqual(seen.loaded, ['https://web.tv.twitch.tv/'])
  assert.equal(seen.userAgent, 'Mozilla/5.0 (Windows NT 10.0) Chrome/126.0.0.0 Safari/537.36')
  assert.equal(page.ipc.listenerCount('tv:key'), 0)
})

// spec 09 R85
test('the window stays on the app\'s own sites and opens no other', () => {
  const { seen, page } = shell('--gamecore-tv=youtube')
  seen.open()
  assert.ok(follows(page, 'https://accounts.google.com/x') && follows(page, 'https://www.youtube.com/tv#/watch'))
  for (const url of ['https://example.org/', 'http://www.youtube.com/', 'https://youtube.com.example.org/', 'file:///C:/']) {
    assert.ok(!follows(page, url) && !follows(page, url, 'will-redirect'), url)
  }
  assert.equal(seen.newWindow.action, 'deny')
})

// spec 09 R85
test('without a network the screen says so, and the app opens once it answers', async () => {
  const { seen, page } = shell('--gamecore-tv=twitch', { online: false })
  seen.open()
  page.emit('did-fail-load', {}, -3, '', '', true)
  assert.equal(seen.loaded.length, 1, 'a page replaced by the next one is not a failure')
  seen.timers.length = 0
  page.emit('did-fail-load', {}, -105, '', '', true)
  assert.match(decodeURIComponent(seen.loaded.at(-1)), /Twitch cannot be reached/)
  await seen.timers.pop()()
  assert.equal(seen.loaded.length, 2)
  seen.online = true
  await seen.timers.pop()()
  assert.equal(seen.loaded.at(-1), 'https://web.tv.twitch.tv/')
})

// spec 09 R85
test('a crashed page gives the library back', () => {
  const { seen, page, exits } = shell('--gamecore-tv=youtube')
  seen.open()
  page.emit('render-process-gone')
  assert.deepEqual(exits, [1])
})
