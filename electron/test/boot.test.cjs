/** interface/main.js: the start, the faults, and what comes back to the screen. */
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { test } = require('node:test')
const { rig, started, settle, FOLDER } = require('./interface-rig.cjs')

const SYSTEMS = ['linux', 'win32']
const bootPage = () => fs.readFileSync(path.join(FOLDER, 'boot.html'), 'utf8')

/** The same on both systems. */
function onBoth(name, body) {
  for (const platform of SYSTEMS) test(`${name} (${platform})`, () => body(platform))
}

// spec 09 R1
onBoth('the screen is covered before anything is waited for', async (platform) => {
  const r = await started({ platform, answers: [false] })
  r.stop()
  assert.equal(r.windows.length, 1)
  assert.equal(r.windows[0].loaded[0].kind, 'file')
  assert.match(r.windows[0].loaded[0].at, /interface[\\/]boot\.html$/)
})

// spec 09 R2
onBoth('the interface replaces the boot page in the same window', async (platform) => {
  const r = await started({ platform })
  assert.equal(r.windows.length, 1)
  assert.deepEqual(r.windows[0].kinds(), ['file', 'url'])
})

// spec 09 R3
test('a server that never answers leaves the boot page up', async () => {
  const r = rig({ answers: [false] })
  r.start()
  await settle(700)
  r.stop()
  assert.ok(r.asked.length >= 2, 'it asked only once')
  assert.deepEqual(r.windows[0].kinds(), ['file'])
})

// spec 09 R4
test('Linux: the window is shown when it has something to show', () => {
  const r = rig()
  r.context.createWindow()
  const [win] = r.windows
  assert.equal(win.shown, false)
  win.emit('ready-to-show')
  assert.equal(win.shown, true)
})

// spec 09 R4
test('Windows: the window is shown fullscreen from its creation, never resized into it', (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  // A hidden one is resized when shown, and Windows paints it white for 100 ms.
  const r = rig({ platform: 'win32' })
  r.context.createWindow()
  const { options } = r.windows[0]
  assert.ok(options.show && options.fullscreen && options.kiosk)
  // Its ground is grey until the first picture: it is there, and not seen.
  assert.equal(options.opacity, 0)
  // Loaded is not drawn: files seen for the first time took 10 s more, and the TV was grey.
  r.windows[0].webContents.emit('did-finish-load')
  assert.equal(r.windows[0].opacity, undefined)
  // On a slow PC it came 6 s after the page, and nothing is drawn before it.
  t.mock.timers.tick(30_000)
  assert.equal(r.windows[0].opacity, undefined)
  r.windows[0].emit('ready-to-show')
  // The picture is made, and not yet on the screen: grey for 0.2 s.
  assert.equal(r.windows[0].opacity, undefined)
  t.mock.timers.tick(500)
  assert.equal(r.windows[0].opacity, 1)
  t.mock.timers.tick(60_000)
  assert.deepEqual(r.warnings, [])
  // Never a window that is there and cannot be seen.
  const silent = rig({ platform: 'win32' })
  silent.context.createWindow()
  silent.windows[0].webContents.emit('did-finish-load')
  t.mock.timers.tick(60_000)
  assert.equal(silent.windows[0].opacity, 1)
  assert.match(silent.warnings[0], /no first picture/)
})

// spec 09 R5
test('the shell cannot start a server', () => {
  for (const file of fs.readdirSync(FOLDER)) {
    assert.doesNotMatch(fs.readFileSync(path.join(FOLDER, file), 'utf8'), /spawn|execFile|uvicorn/, file)
  }
})

// spec 09 R6
test('whether the server is ready is asked of /api/ready only', async () => {
  const r = await started({ answers: [false, true] })
  await settle(300)
  assert.deepEqual([...new Set(r.asked)], ['http://127.0.0.1:8765/api/ready'])
  assert.deepEqual(r.windows[0].kinds(), ['file', 'url'])
})

// spec 09 R7
test('only the word of the interface ends the start', async () => {
  const r = await started()
  assert.deepEqual(r.coverCalls, [], 'the cover asked for its page before the interface was up')
  r.tell('boot:ready', { steps: { theme: true } })
  r.tell('boot:ready', {})
  assert.deepEqual(r.coverCalls, ['warm'])
})

// spec 09 R8
test('the boot page needs nothing but itself, and paints no ground', () => {
  const html = bootPage()
  assert.doesNotMatch(html, /https?:|<script|src=|href=|url\(|@import/i)
  assert.match(html, /background:\s*transparent/)
  assert.doesNotMatch(html, /#09090f/i)
})

// spec 09 R9
onBoth('a page that dies brings the boot page back, then the interface', async (platform) => {
  const r = await started({ platform })
  r.windows[0].gone()
  await settle()
  assert.deepEqual(r.windows[0].kinds(), ['file', 'url', 'file', 'url'])
})

// spec 09 R15
test('nothing is addressed by a name to look up, nor through a proxy', async () => {
  const r = await started()
  for (const at of [...r.asked, ...r.posts.map(({ url }) => url), r.windows[0].loaded[1].at]) {
    assert.match(at, /^http:\/\/127\.0\.0\.1:8765(\/|$)/)
  }
  assert.ok(r.switches.includes('no-proxy-server'))
})

// spec 09 R16
test("Windows' own scaling does not zoom the interface a second time", () => {
  const windows = rig({ platform: 'win32' }).switches, linux = rig().switches
  assert.ok(windows.includes('high-dpi-support=1') && windows.includes('force-device-scale-factor=1'))
  assert.ok(!linux.includes('force-device-scale-factor=1'), 'the desktop scales it there')
  assert.ok(linux.includes('enable-transparent-visuals') && !windows.includes('enable-transparent-visuals'))
})

// spec 09 R17
test('the end of the Windows session is no fault', async () => {
  const r = await started({ platform: 'win32' })
  r.windows[0].emit('session-end')
  r.windows[0].emit('closed')
  assert.equal(r.windows.length, 1)
})

// spec 09 R14
onBoth('each stop signal stops the shell', async (platform) => {
  for (const signal of ['SIGTERM', 'SIGINT', 'SIGHUP']) {
    const r = await started({ platform })
    r.signals.emit(signal)
    r.windows[0].emit('closed')
    assert.deepEqual([r.quits.length, r.windows.length], [1, 1], signal)
  }
})

// spec 09 R18
onBoth('a window that dies is replaced, and the new one reaches the interface', async (platform) => {
  const r = await started({ platform })
  r.windows[0].emit('closed')
  await settle()
  assert.equal(r.windows.length, 2)
  assert.deepEqual(r.windows[1].kinds(), ['file', 'url'])
  assert.deepEqual(r.coverCalls, ['close'], 'the cover outlived the page that takes it down')
})

// spec 09 R18
onBoth('a window made again under a game stays hidden', async (platform) => {
  const r = await started({ platform })
  r.tell('shell:session-screen', { owned: true })
  r.windows[0].emit('closed')
  r.windows[1].emit('ready-to-show')
  r.stop()
  assert.equal(r.windows[1].shown, false)
})

// spec 09 R18
onBoth('a window that cannot stay is not made for ever, and the end is a failure', async (platform) => {
  const r = await started({ platform })
  for (let i = 0; i < 5; i++) r.windows.at(-1).emit('closed')
  r.stop()
  assert.equal(r.windows.length, 4)
  // Code 0 would be "the player leaves": nothing would start the interface again.
  assert.deepEqual([r.quits, r.exits], [[], [1]])
})

// spec 09 R19
onBoth('the interface asks for the pad each time it comes back', async (platform) => {
  const r = await started({ platform })
  const asked = () => r.posts.filter(({ url }) => url.endsWith('/api/games/interface')).length
  const [win] = r.windows
  win.show()
  r.tell('boot:ready', {})
  assert.equal(asked(), 1, 'started from the desktop, that is in front')
  r.tell('shell:session-screen', { owned: true })
  assert.equal(asked(), 1, 'the game has the pad')
  assert.equal(win.shown, false)
  win.show()
  win.focus()
  r.tell('shell:session-screen', { owned: true })
  assert.equal(asked(), 2, 'a window that hides kept the pad')
  r.tell('shell:session-screen', { owned: false })
  assert.equal(asked(), 3)
  assert.ok(win.shown && win.focused)
})

// spec 09 R20
test('a page the server was not there to give is loaded again', async () => {
  const r = await started()
  const [win] = r.windows
  win.loadFailed(-3)            // replaced by the next one
  win.loadFailed(-102, false)   // a frame
  await settle()
  assert.deepEqual(win.kinds(), ['file', 'url'])
  win.loadFailed()
  await settle()
  assert.deepEqual(win.kinds(), ['file', 'url', 'file', 'url'])
})

// spec 09 R22
test('Windows: the main window is kept over its whole monitor', async () => {
  const guarded = async (options) => (await started(options)).windows[0].hears('leave-full-screen')
  assert.ok(await guarded({ platform: 'win32' }))
  assert.ok(!await guarded({ platform: 'win32', env: { GAMECORE_URL: 'http://127.0.0.1:5173' } }), "a developer's window")
})

test('hidden behind a game, the page still relays the news of the server', async () => {
  assert.equal((await started()).windows[0].options.webPreferences.backgroundThrottling, false)
})

test('windows that close end the shell only when it was leaving', async () => {
  const r = await started()
  r.app.emit('window-all-closed')
  assert.deepEqual(r.quits, [])
  r.app.emit('before-quit')
  r.windows[0].emit('closed')
  await settle()
  assert.equal(r.windows.length, 1, 'taken for a fault')
  r.app.emit('window-all-closed')
  assert.deepEqual(r.quits, [0])
})

test('in development: the page of the development server, in a window, and no real power off', async () => {
  const r = await started({ env: { GAMECORE_URL: 'http://127.0.0.1:5173' } })
  assert.equal(r.windows[0].loaded[1].at, 'http://127.0.0.1:5173')
  assert.ok(!r.windows[0].options.kiosk && !r.windows[0].options.fullscreen)
  globalThis.fetch = async () => ({ ok: false, status: 404 })
  r.tell('system:shutdown')
  await settle(20)
  assert.deepEqual(r.execs, [])
})

// spec 05 R74
test('Linux: what lies over a game leaves no line of it at the edges', () => {
  // Chromium makes a window of exactly the screen's size one pixel smaller there.
  assert.deepEqual({ ...rig().context.interfaceBounds() }, { x: 0, y: 0, width: 3841, height: 2161 })
  assert.deepEqual({ ...rig({ platform: 'win32' }).context.interfaceBounds() }, { x: 0, y: 0, width: 3840, height: 2160 })
})
