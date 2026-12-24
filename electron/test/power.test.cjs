/** interface/power.js: the commands, and the window after a wake. Nothing is switched off. */
const assert = require('node:assert/strict')
const { test } = require('node:test')
const { register, registerPowerIpc } = require('../interface/power.js')

/** Presses one entry of the power menu. @returns what was asked of the server, then run here */
async function press(what, options) {
  const handlers = new Map(), order = []
  registerPowerIpc({
    ipcMain: { on: (channel, fn) => handlers.set(channel, fn) },
    exec: (command, { windowsHide }) => { assert.ok(windowsHide, 'cmd.exe opens its own window'); order.push(command) },
    backend: { tell: async (route) => { order.push(route); return options.answers ?? false } },
    ...options,
  })
  await handlers.get(`system:${what}`)()
  return order
}

// spec 09 R35
test('the server ends the games and switches off: nothing is run here', async () => {
  assert.deepEqual(await press('reboot', { platform: 'win32', answers: true }), ['/api/power/reboot'])
  assert.deepEqual(await press('shutdown', { platform: 'linux', answers: true }), ['/api/power/shutdown'])
})

// spec 09 R35
test('a server that does not answer does not keep the PC on', async () => {
  const last = async (...args) => (await press(...args)).at(-1)
  assert.equal(await last('reboot', { platform: 'win32' }), 'shutdown /r /f /t 0')
  assert.equal(await last('shutdown', { platform: 'win32' }), 'shutdown /s /f /t 0')
  assert.equal(await last('shutdown', { platform: 'win32', appMode: true }), 'shutdown /s /t 0', 'unsaved work of other programs')
  const linux = 'sudo -n /usr/lib/gamecore/gamecore-helper'
  assert.equal(await last('reboot', { platform: 'linux' }), `${linux} reboot || systemctl reboot`)
  assert.equal(await last('shutdown', { platform: 'linux' }), `${linux} poweroff || systemctl poweroff`)
  assert.deepEqual(await press('shutdown', { platform: 'linux', isDev: true }), ['/api/power/shutdown'])
})

test('a server that still writes a save is waited for, and one that hangs is not', async () => {
  let isAlive = true, answers
  const looks = []
  const backend = { tell: () => new Promise((done) => { answers = done }),
    isReady: async () => { looks.push(isAlive); if (looks.length === 3) answers(true); return isAlive } }
  const press = async () => {
    let run
    const commands = []
    registerPowerIpc({ ipcMain: { on: (channel, fn) => { if (channel === 'system:shutdown') run = fn } },
      platform: 'linux', backend, exec: (command) => commands.push(command), patience: 5 })
    await run()
    return commands.length
  }
  assert.equal(await press(), 0)
  assert.equal(looks.length, 3)
  isAlive = false
  assert.equal(await press(), 1)
})

test('a command that fails too is written down: the PC stays on', (t) => {
  const { mock } = t.mock.method(console, 'error', () => {})
  let run
  const pressed = new Promise((done) => {
    registerPowerIpc({ ipcMain: { on: (channel, fn) => { if (channel === 'system:shutdown') run = fn } }, platform: 'linux',
      backend: { tell: async () => false }, exec: (_command, _options, ended) => { ended(new Error('refused')); ended(null); done() } })
  })
  run()
  return pressed.then(() => assert.deepEqual(mock.calls.map(({ arguments: words }) => words), [['[power] shutdown:', 'refused']]))
})

/** @returns what the window was asked, after `event` */
async function woken(event, { owned = false, win = true, isDev = false } = {}) {
  const calls = [], on = {}
  const listen = { on: (name, fn) => { on[name] = fn } }
  const window = { isFullScreen: () => false, setFullScreen: (v) => calls.push(`fullscreen:${v}`),
    show: () => calls.push('show'), focus: () => calls.push('focus'),
    webContents: { send: (channel) => calls.push(`send:${channel}`), invalidate: () => calls.push('repaint') } }
  register({ app: { whenReady: async () => {} }, ipcMain: listen, powerMonitor: listen,
    getWindow: () => (win ? window : null), sessionOwnsScreen: () => owned, isDev })
  if (event === 'resume') assert.ok(!on.resume, 'subscribed before Electron is ready')
  await null
  on[event]()
  return calls
}

const IN_FRONT = ['fullscreen:true', 'show', 'focus', 'repaint']

// spec 09 R36
test('a wake puts the interface back in front, and tells it', async () => {
  assert.deepEqual(await woken('resume'), [...IN_FRONT, 'send:power:resume'])
  assert.deepEqual(await woken('resume', { owned: true }), [])
  assert.deepEqual(await woken('resume', { win: false }), [])
  assert.deepEqual(await woken('resume', { isDev: true }), ['show', 'focus', 'repaint', 'send:power:resume'], "a developer's desktop")
})

// spec 09 R37
test('a wake the page heard of from the server: no echo, and not over a game', async () => {
  assert.deepEqual(await woken('shell:wake-window'), IN_FRONT)
  assert.deepEqual(await woken('shell:wake-window', { owned: true }), [])
})
