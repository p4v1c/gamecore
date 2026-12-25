/**
 * electron/discord/main.js: what `--discord` adds to the browser.
 * Electron is a double; the server's end of the line is a real connection.
 */
const assert = require('node:assert/strict')
const { EventEmitter, once } = require('node:events')
const { existsSync } = require('node:fs')
const net = require('node:net')
const readline = require('node:readline')
const { test } = require('node:test')
const { isDiscord, account, connect, drive, confine, shareScreen, soundFirst } = require('../main.js')

const event = (more = {}) => ({ stopped: false, preventDefault() { this.stopped = true }, ...more })

const until = async (condition, what) => {
  for (let i = 0; !condition(); i++) { assert.ok(i < 500, `never happened: ${what}`); await new Promise((done) => setTimeout(done, 10)) }
}

async function rig(t, { listening = true } = {}) {
  const calls = []
  const call = (name) => (...args) => { calls.push([name, ...args].join(' ')) }
  const app = Object.assign(new EventEmitter(), { exit: call('exit') })
  const win = Object.assign(new EventEmitter(), {
    show: call('show'), focus: call('focus'), hide: call('hide'),
    webContents: Object.assign(new EventEmitter(), {
      asked: [],
      executeJavaScript() { return new Promise((done) => this.asked.push(done)) },
    }),
  })
  const server = net.createServer()
  await new Promise((done) => server.listen(0, '127.0.0.1', done))
  const env = { GAMECORE_DISCORD_PORT: String(server.address().port), GAMECORE_DISCORD_TOKEN: 'only-ours' }
  if (!listening) await new Promise((done) => server.close(done))

  const arrived = once(server, 'connection')
  const link = connect(env)
  t.after(() => { link.destroy(); server.close() })
  drive({ app, win, save: call('save'), link })
  if (!listening) return { calls }
  const [backend] = await arrived
  const said = []
  readline.createInterface({ input: backend }).on('line', (line) => said.push(line))
  await until(() => said.length, 'its first line')
  return { app, win, backend, calls, said, env }
}

// spec 09 R58
test('only Discord itself counts as Discord', () => {
  for (const url of ['https://discord.com/app', 'https://canary.discord.com/channels/@me']) assert.ok(isDiscord(url), url)
  for (const url of ['http://discord.com/app', 'https://discord.com.example.org/', 'https://notdiscord.com/',
    'https://example.org/?https://discord.com/', 'file:///etc/passwd', 'javascript:0', 'null', '', undefined]) assert.ok(!isDiscord(url), String(url))
})

// spec 09 R58
test('the page it is on says whether an account is connected', () => {
  assert.equal(account('https://discord.com/channels/@me'), 'in')
  assert.equal(account('https://discord.com/login?redirect_to=%2Fchannels%2F%40me'), 'out')
  assert.equal(account('https://discord.com/register'), 'out')
  assert.equal(account('https://discord.com/app'), null, 'the loading page knows nothing yet')
  assert.equal(account('https://example.org/channels/1'), null)
})

// spec 09 R59
test('it says who it is first, and keeps the token from what it starts', async (t) => {
  const { said, env } = await rig(t)
  assert.deepEqual(said, ['only-ours'])
  assert.equal(env.GAMECORE_DISCORD_TOKEN, undefined)
})

// spec 09 R60
test('it shows and hides on the backend\'s orders, and ignores anything else', async (t) => {
  const { backend, calls, said } = await rig(t)
  backend.write('show\nconstructor\n\nexit\nhide\n')
  await until(() => calls.includes('hide'), 'the last order')
  await until(() => said.length === 2, 'its answer')
  assert.deepEqual(calls, ['show', 'focus', 'hide'])
  assert.deepEqual(said, ['only-ours', 'shown'])
})

// spec 09 R61
for (const [how, leave] of [['closes', (s) => s.end()], ['is killed', (s) => s.resetAndDestroy()]]) {
  test(`it ends when the backend ${how}, after what Discord saved is on disk`, async (t) => {
    const { backend, calls } = await rig(t)
    leave(backend)
    await until(() => calls.length === 2, 'its end')
    assert.deepEqual(calls, ['save', 'exit 0'])
  })
}

// spec 09 R61
test('no backend to answer to: it does not stay', async (t) => {
  const { calls } = await rig(t, { listening: false })
  await until(() => calls.includes('exit 0'), 'its end')
})

// spec 09 R62
test('closing the window only asks: a closed window would end the call', async (t) => {
  const { app, win, said } = await rig(t)
  const asked = event()
  win.emit('close', asked)
  assert.ok(asked.stopped)
  await until(() => said.length === 2, 'the question')
  assert.equal(said[1], 'close')

  app.emit('before-quit')
  const quitting = event()
  win.emit('close', quitting)
  assert.ok(!quitting.stopped, 'or the box could not shut down')
})

// spec 09 R62
test('the pad gesture asks each time it is made', async (t) => {
  const { win, said } = await rig(t)
  win.webContents.emit('did-finish-load')
  for (let i = 0; i < 2; i++) {
    win.webContents.asked[i]()
    await until(() => said.length === i + 2, 'the question')
    assert.equal(said.at(-1), 'close')
  }
})

// spec 09 R63
test('the view stays on Discord, but what is embedded in it may go anywhere', () => {
  const guest = Object.assign(new EventEmitter(), { setWindowOpenHandler(fn) { this.open = fn } })
  const told = []
  let refused = 0
  let crashed = 0
  confine(guest, { tell: (...words) => told.push(words.join(' ')), refused: () => { refused++ }, crashed: () => { crashed++ } })
  const go = (name, url, isMainFrame = true) => { const e = event({ isMainFrame }); guest.emit(name, e, url); return !e.stopped }

  assert.ok(go('will-navigate', 'https://discord.com/login'))
  assert.ok(!go('will-navigate', 'https://example.org/'))
  assert.ok(!go('will-redirect', 'https://example.org/'))
  assert.ok(go('will-redirect', 'https://newassets.hcaptcha.com/', false), 'a captcha in a frame')
  assert.equal(guest.open({ url: 'https://example.org/' }).action, 'deny')
  assert.equal(refused, 3)

  for (const page of ['/login', '/app', '/channels/@me', '/channels/1/2']) guest.emit('did-navigate-in-page', {}, `https://discord.com${page}`)
  assert.deepEqual(told, ['account out', 'account in', 'account in'], 'nothing from the loading page')

  guest.emit('render-process-gone', {}, { reason: 'oom' })
  assert.equal(crashed, 1, 'a dead page has no way back by itself')
})

// spec 09 R64
test('sharing shows the whole screen the console plays on, without asking which', async () => {
  const session = { setDisplayMediaRequestHandler(fn) { this.asks = fn }, registerPreloadScript(script) { this.script = script } }
  const win = { getBounds: () => 'the television' }
  const screen = { getDisplayMatching: (where) => ({ id: where === 'the television' ? 60 : 1 }) }
  let screens = Promise.resolve([{ id: 'screen:1:0', display_id: '1' }, { id: 'screen:2:0', display_id: '60' }])
  const sounds = []
  const startSound = async (page) => { sounds.push(page); if (page === 'broken') throw new Error('no recorder') }
  shareScreen(session, { win, screen, desktopCapturer: { getSources: () => screens }, startSound })
  assert.ok(existsSync(session.script.filePath))
  const shared = (request = {}) => new Promise((done) => session.asks(request, done))

  assert.equal((await shared()).video.id, 'screen:2:0')
  assert.deepEqual(sounds, [], 'the sound is only prepared for a page that wants it')
  for (const frame of ['the page', 'broken']) {
    assert.equal((await shared({ audioRequested: true, frame })).video.id, 'screen:2:0', 'the sound never holds the screen back')
  }
  assert.deepEqual(sounds, ['the page', 'broken'])
  screens = Promise.resolve([{ id: 'screen:0:0', display_id: '' }])
  assert.equal((await shared()).video.id, 'screen:0:0', 'one that does not say which it is')
  for (const none of [Promise.resolve([]), Promise.reject(new Error('Failed to get sources.'))]) {
    screens = none
    assert.equal(await shared({ audioRequested: true }), null, 'refused: an error here would open a dialog no pad can close')
  }
  assert.equal(sounds.length, 2, 'no recording for a screen that is not shared')
})

test('the process that plays the call goes before the game, each time it starts', (t) => {
  t.mock.timers.enable({ apis: ['setInterval'] })
  const ran = []
  let processes = [{ pid: 7, type: 'Browser' }]
  const app = { getAppMetrics: () => processes }
  const run = (command, args) => ran.push([command, ...args].join(' '))
  soundFirst(app, { platform: 'win32', run })
  soundFirst(app, { platform: 'linux', run })
  t.mock.timers.tick(2000)
  assert.deepEqual(ran, [], 'nothing has played yet')
  const audio = (pid) => ({ pid, type: 'Utility', serviceName: 'audio.mojom.AudioService' })
  processes = [...processes, audio(8)]
  t.mock.timers.tick(6000)
  assert.deepEqual(ran, ['chrt --rr --all-tasks --pid 8 8'], 'once')
  processes = [audio(9)]
  t.mock.timers.tick(2000)
  assert.equal(ran[1], 'chrt --rr --all-tasks --pid 8 9')
})
