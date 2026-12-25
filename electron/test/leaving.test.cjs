/** interface/desktop.js and the end of interface/main.js: the desktop, and GameCore as an application. */
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { test } = require('node:test')
const { leaveToDesktop } = require('../interface/desktop.js')
const { rig, started, settle, temporaryFolder } = require('./interface-rig.cjs')

const APPLICATION = { GAMECORE_CONSOLE_MODE: '0' }
const note = (folder) => path.join(folder, 'gamecore/leave-to-desktop')

// spec 09 R11
test('Linux: the console session is asked for the desktop, whatever the capitals of its name', async (t) => {
  for (const names of [{ DESKTOP_SESSION: 'gamecore' }, { XDG_SESSION_DESKTOP: 'GameCore' }, { XDG_CURRENT_DESKTOP: 'GameCore:KDE' }]) {
    const folder = temporaryFolder(t)
    const r = rig({ env: { ...names, XDG_RUNTIME_DIR: folder } })
    r.tell('system:quit')
    await settle(20)
    assert.ok(Date.parse(fs.readFileSync(note(folder), 'utf8').trim()), JSON.stringify(names))
    // Windows keeps no such permissions.
    if (process.platform !== 'win32') assert.equal(fs.statSync(path.dirname(note(folder))).mode & 0o777, 0o700)
    assert.deepEqual([r.quits.length, r.execs], [1, []])
  }
})

// spec 09 R11
test("Linux: on somebody else's desktop, GameCore only closes", async (t) => {
  const folder = temporaryFolder(t)
  const r = rig({ env: { DESKTOP_SESSION: 'plasma', XDG_CURRENT_DESKTOP: 'KDE', XDG_RUNTIME_DIR: folder } })
  r.tell('system:quit')
  await settle(20)
  assert.ok(!fs.existsSync(note(folder)))
  assert.equal(r.quits.length, 1)
})

test('a session that cannot be asked does not keep the player', async () => {
  const r = rig({ env: { DESKTOP_SESSION: 'gamecore' } })
  r.tell('system:quit')
  await settle(20)
  assert.equal(r.quits.length, 1)
})

// spec 09 R12
test('the server is told before the desktop is there, and again at the next start', async () => {
  for (const platform of ['linux', 'win32']) {
    const r = await started({ platform })
    r.tell('system:quit')
    await settle(20)
    assert.deepEqual(r.posts.map(({ url, body }) => [new URL(url).pathname, body.active]),
      [['/api/standby/desktop', false], ['/api/standby/desktop', true]])
    assert.deepEqual([r.quits.length, r.execs, r.exits], [1, [], []], 'it opens no desktop itself')
  }
})

// spec 09 R12
test('a server that still writes a last save is waited for, and one that hangs is not', async () => {
  for (const isAlive of [true, false]) {
    let answers, looks = 0
    const order = []
    const backend = { tell: () => new Promise((done) => { answers = done }),
      isReady: async () => { if (++looks === 3) { order.push('saved'); answers(true) } return isAlive } }
    await leaveToDesktop({ quit: () => order.push('quit'), backend, platform: 'win32', env: {}, patience: 5 })
    assert.deepEqual(order, isAlive ? ['saved', 'quit'] : ['quit'])
  }
})

// spec 09 R13 // spec 09 R24
test('closed by its desktop, an application leaves; a console makes its window again', async () => {
  for (const platform of ['linux', 'win32']) {
    for (const [env, windows] of [[APPLICATION, 1], [{}, 2]]) {
      const r = await started({ platform, env })
      const [win] = r.windows
      assert.equal(win.options.webPreferences.additionalArguments.includes('--gamecore-app'), env === APPLICATION)
      win.emit('close')
      win.emit('closed')
      await settle(20)
      r.stop()
      assert.deepEqual([r.windows.length, r.quits.length], [windows, 2 - windows])
    }
  }
})

// spec 09 R24
test('a second start brings the application to the front, not over a game', async () => {
  const r = await started({ env: APPLICATION })
  const [win] = r.windows
  win.minimized = true
  r.app.emit('second-instance')
  assert.ok(!win.minimized && win.shown && win.focused)
  r.tell('shell:session-screen', { owned: true })
  r.app.emit('second-instance')
  assert.equal(win.shown, false)
})

// spec 09 R24
test('the second start itself ends at once, and a console is never one', async () => {
  const second = await started({ env: APPLICATION, isFirst: false })
  assert.deepEqual([second.windows.length, second.quits.length], [0, 1])
  const console_ = await started({ isFirst: false })
  assert.deepEqual([console_.locks(), console_.windows.length], [0, 1])
})
