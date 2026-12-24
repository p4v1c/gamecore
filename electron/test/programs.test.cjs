/**
 * main.js and program.js: which program this is, and what must never change, or every
 * sign-in and favourite is lost: the address, the profile folders, the partitions.
 */
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { test } = require('node:test')
const vm = require('node:vm')
const { rig, started, temporaryFolder } = require('./interface-rig.cjs')
const { opened, source, SHELL } = require('./program-rig.cjs')

function chosen(args, load = () => {}) {
  const files = [], exits = [], lines = [], on = {}
  vm.runInNewContext(source('main.js'), {
    process: { argv: ['gamecore', ...args], on: (event, handler) => { on[event] = handler } },
    console: { error: (...words) => lines.push(words.join(' ')) },
    require: (file) => {
      if (file === 'electron') return { app: { exit: (code) => exits.push(code) } }
      files.push(file)
      load(file)
    },
  })
  return { files, exits, lines, on }
}

// spec 09 R23
test('each flag opens its own program, and none opens the interface', () => {
  const files = (...args) => chosen(args).files
  assert.deepEqual(files(), ['./interface/main.js'])
  assert.deepEqual(files('--gamecore-browser'), ['./browser/main.js'])
  assert.deepEqual(files('--gamecore-browser', '--discord'), ['./browser/main.js'])
  assert.deepEqual(files('--gamecore-tv=youtube'), ['./tv/main.js'])
  assert.deepEqual(files('--ozone-platform=x11', 'electron', '--gamecore-browser', 'https://example.org/'), ['./browser/main.js'])
  assert.deepEqual(files('https://example.org/?--gamecore-tv=youtube'), ['./interface/main.js'], 'an address chose')
  assert.deepEqual(files('--ozone-platform=x11', 'http://127.0.0.1:40123/?token=ab12'), ['./wizard/main.js'])
  assert.deepEqual(files('http://127.0.0.1:40123.example.org/?token=ab12'), ['./interface/main.js'])
})

// spec 09 R21
test('an error nobody caught is written down and opens no box', () => {
  const { on, lines } = chosen([])
  on.uncaughtException(new Error('write EPIPE'))
  assert.deepEqual(lines, ['[shell] uncaught: Error: write EPIPE'])
})

test('a program that cannot load ends with a failure, not with a black TV', () => {
  assert.deepEqual(chosen([], () => { throw new Error('a file is missing') }).exits, [1])
})

// spec 09 R23
test('each program has its profile folder and its partition, the ones of the Python editions', async () => {
  const PROGRAMS = [
    ['browser/main.js', ['https://example.org/'], 'gamecore-browser', 'persist:web'],
    ['browser/main.js', ['--portal-check=http://127.0.0.1:8765/', 'http://hotel.example/'], 'gamecore-portal', 'persist:web'],
    ['browser/main.js', ['--discord'], 'gamecore-discord', 'persist:web'],
    ['tv/main.js', ['--gamecore-tv=youtube'], 'gamecore-youtube', 'persist:tv'],
    ['tv/main.js', ['--gamecore-tv=twitch'], 'gamecore-twitch', 'persist:tv'],
  ]
  for (const platform of ['linux', 'win32']) {
    for (const [file, args, folder, partition] of PROGRAMS) {
      const { paths, partitions, windows, switches } = await opened(file, args, { platform })
      assert.deepEqual([paths.name, paths.userData], [folder, path.join('/appData', folder)])
      assert.deepEqual([...new Set(partitions)], [partition], folder)
      assert.equal(windows.length, 1)
      assert.equal(windows[0].options.frame, false)
      assert.equal(windows[0].options.roundedCorners, false, 'Electron rounds the corners on Linux')
      assert.equal(switches.includes('force-device-scale-factor=1'), platform === 'win32')
      assert.doesNotMatch(paths.agent, /Electron|gamecore/i)
    }
  }
})

test('the interface keeps its profile folder and its address', async () => {
  for (const platform of ['linux', 'win32']) {
    const { paths } = rig({ platform })
    assert.deepEqual([paths.name, paths.userData], ['gamecore-electron', path.join('/appdata', 'gamecore-electron')])
  }
  // What a page stores belongs to its address: `localhost` would lose it.
  for (const [env, address] of [[{}, 'http://127.0.0.1:8765'], [{ GAMECORE_BACKEND_PORT: '18765' }, 'http://127.0.0.1:18765']]) {
    const { windows } = await started({ env })
    assert.equal(windows[0].loaded[1].at, address)
    assert.equal(windows[0].options.webPreferences.partition, undefined)
  }
  // Electron falls back on this name for the folder.
  const { name, productName } = JSON.parse(source('package.json'))
  assert.deepEqual([name, productName], ['gamecore-electron', undefined])
})

/** A profile folder with one stored value in it. */
function store(appData, name, value) {
  const folder = path.join(appData, name, 'Local Storage/leveldb')
  fs.mkdirSync(folder, { recursive: true })
  fs.writeFileSync(path.join(folder, '000003.log'), value)
}
const stored = (appData, name) => fs.readFileSync(path.join(appData, name, 'Local Storage/leveldb/000003.log'), 'utf8')

// spec 09 R23
test("Linux: the player's settings come from the folder the Python edition really used, once", (t) => {
  const appData = temporaryFolder(t)
  store(appData, 'Electron', 'favourites')
  rig({ appData })
  assert.equal(stored(appData, 'gamecore-electron'), 'favourites')
  assert.deepEqual(fs.readdirSync(path.join(appData, 'gamecore-electron')), ['Local Storage'])
  assert.equal(stored(appData, 'Electron'), 'favourites', 'other programs use that folder')
  store(appData, 'gamecore-electron', 'newer')
  rig({ appData })
  assert.equal(stored(appData, 'gamecore-electron'), 'newer')
})

test('a copy that a power cut stopped is made again', (t) => {
  const appData = temporaryFolder(t)
  store(appData, 'Electron', 'favourites')
  fs.mkdirSync(path.join(appData, 'gamecore-electron/Local Storage.partial/leveldb/half'), { recursive: true })
  rig({ appData })
  assert.equal(stored(appData, 'gamecore-electron'), 'favourites')
  assert.deepEqual(fs.readdirSync(path.join(appData, 'gamecore-electron/Local Storage/leveldb')), ['000003.log'])
})

test('a player without the Python edition, and Windows, are given nothing', (t) => {
  const appData = temporaryFolder(t)
  rig({ appData })
  assert.deepEqual(fs.readdirSync(appData), [])
  store(appData, 'Electron', "another program's")
  rig({ appData, platform: 'win32' })
  assert.deepEqual(fs.readdirSync(appData), ['Electron'])
})

// spec 09 R23
test('the folder carries all it loads', () => {
  const files = fs.readdirSync(SHELL, { recursive: true })
    .filter((file) => file.endsWith('.js') && !/^(node_modules|test|discord)\b/.test(file))
  assert.ok(files.length > 15)
  const builtIn = new Set(['electron', ...require('node:module').builtinModules])
  for (const file of files) {
    for (const [, id] of source(file).matchAll(/require\('([^']+)'\)/g)) {
      if (builtIn.has(id) || id === '../discord/main.js') continue
      const target = path.join(SHELL, path.dirname(file), id)
      assert.ok(id.startsWith('.') && target.startsWith(SHELL) && fs.existsSync(target), `${file} loads ${id}`)
    }
  }
})

test('the installer has a window of its own, keeps nothing and shows no other site', async () => {
  const address = 'http://127.0.0.1:40123/?token=ab12'
  const { windows: [win], kept, web, awake } = await opened('wizard/main.js', [address])
  assert.deepEqual(awake, ['prevent-display-sleep'], 'the desktop would lock over a long install')
  assert.equal(win.shown, address)
  assert.deepEqual(kept, [win])
  assert.ok(win.options.fullscreen && !win.options.webPreferences.partition.startsWith('persist:'))
  const isStopped = (url) => {
    let stopped = false
    win.webContents.emit('will-navigate', { url, preventDefault: () => { stopped = true } })
    return stopped
  }
  assert.deepEqual([isStopped('http://127.0.0.1:40123/'), isStopped('https://example.org/')], [false, true])
  assert.equal(win.webContents.opens().action, 'deny')
  web.request(null, 'media', (isAllowed) => assert.equal(isAllowed, false), { mediaTypes: ['video'] })
})
