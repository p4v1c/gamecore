/** browser/main.js: that the window really uses the modules tested in the other files. */
const assert = require('node:assert/strict')
const { test } = require('node:test')
const { opened, fakePage, settle } = require('./program-rig.cjs')

const FILE = 'browser/main.js'
const WEB = ['https://example.org/']
const DISCORD = ['--discord']
const PORTAL = ['--portal-check=http://127.0.0.1:8765/check', 'http://hotel.example/']

// spec 09 R54 // spec 09 R55
test('its session refuses what no pad can answer, and watches what reaches this PC', async () => {
  const { web } = await opened(FILE, WEB)
  const asks = (permission) => {
    let granted
    web.request(null, permission, (answer) => { granted = answer }, { requestingUrl: WEB[0], isMainFrame: true })
    return granted
  }
  assert.deepEqual([asks('geolocation'), asks('fullscreen')], [false, true])
  assert.equal(web.check(null, 'geolocation', WEB[0]), false)
  assert.equal(typeof web.before, 'function')
})

// spec 09 R53
test("a page's questions are asked in the window, and nothing is downloaded", async () => {
  const { dialog, web, windows } = await opened(FILE, WEB)
  await dialog.showMessageBox({ message: 'Sure?', buttons: ['OK', 'Cancel'] })
  assert.match(windows[0].webContents.ran[0], /^gcbAsk\("Sure\?", true\)$/)
  let stopped = false
  web.emit('will-download', { preventDefault: () => { stopped = true } })
  assert.ok(stopped)
})

test('the view gets our preload and our profile, whatever the page asked, and no Node', async () => {
  const { windows } = await opened(FILE, WEB)
  const prefs = { nodeIntegration: true, contextIsolation: false, preload: '/theirs.js' }, params = { partition: 'theirs' }
  windows[0].webContents.emit('will-attach-webview', {}, prefs, params)
  assert.match(prefs.preload, /browser[\\/]guest-preload\.js$/)
  assert.deepEqual([prefs.nodeIntegration, prefs.contextIsolation, params.partition], [false, true, 'persist:web'])
})

// spec 09 R49 // spec 09 R53
test('its page is driven through the router, opens no window and no file picker', async () => {
  for (const args of [WEB, DISCORD]) {
    const { windows, confined } = await opened(FILE, args)
    const guest = fakePage(), before = guest.sendInputEvent
    windows[0].webContents.emit('did-attach-webview', {}, guest)
    assert.notEqual(guest.sendInputEvent, before)
    assert.ok(guest.commands.includes('Page.setInterceptFileChooserDialog'))
    if (args === DISCORD) assert.deepEqual(confined, [guest])
    else assert.equal(guest.opens({ url: 'https://advert.example/' }).action, 'deny')
  }
})

test('what the player signed in to is on disk within ten seconds', async () => {
  const { timers, saved } = await opened(FILE, WEB)
  timers.find(({ ms }) => ms === 10000).fn()
  assert.deepEqual(saved, { storage: 1, cookies: 1 })
})

// spec 09 R22
test('it covers its monitor, and only Discord starts hidden', async () => {
  for (const args of [WEB, PORTAL, DISCORD]) {
    const { windows, kept } = await opened(FILE, args)
    assert.deepEqual(kept, windows)
    assert.equal(windows[0].options.show, args !== DISCORD)
  }
})

test('the sign-in page of a Wi-Fi closes once the internet is open, not before', async () => {
  let state = 'portal'
  const { timers, windows, quits } = await opened(FILE, PORTAL, { fetch: async () => ({ json: async () => ({ state }) }) })
  const { ran } = windows[0].webContents
  const { fn: ask } = timers.find(({ ms }) => ms === 3000)
  const count = timers.length
  await ask()
  assert.deepEqual([ran, timers.length], [[], count])
  state = 'online'
  await ask()
  assert.deepEqual([ran, quits], [['gcbConnected()'], []])
  timers.at(-1).fn()
  await settle()
  assert.deepEqual(quits, [0])
})
