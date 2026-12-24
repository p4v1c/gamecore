/**
 * main.js and program.js: which program this is, and what must never change, or every
 * sign-in and favourite is lost: the address, the profile folders, the partitions.
 */
const assert = require('node:assert/strict')
const { EventEmitter } = require('node:events')
const fs = require('node:fs')
const path = require('node:path')
const { test } = require('node:test')
const vm = require('node:vm')
const { rig, started } = require('./interface-rig.cjs')

const SHELL = path.join(__dirname, '..')
const source = (file) => fs.readFileSync(path.join(SHELL, file), 'utf8')
/** What `discord/main.js` gives: docs/architecture/shell.md. */
const DISCORD = { START: 'https://discord.com/app', isDiscord: (url) => new URL(url).host === 'discord.com',
  drive: () => () => {}, shareScreen() {}, confine() {} }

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

/** A program run up to its window, on this system. */
async function opened(file, args, platform) {
  const paths = {}, switches = [], windows = [], partitions = []
  const app = new EventEmitter()
  Object.assign(app, { userAgentFallback: 'Chrome/1 gamecore-electron/1.0.0 Electron/45.8.2 Safari/1',
    commandLine: { appendSwitch: (...words) => switches.push(words.join('=')) }, whenReady: async () => {},
    getPath: (name) => `/${name}`, setName: (name) => { paths.name = name }, setPath: (key, folder) => { paths[key] = folder } })
  class BrowserWindow extends EventEmitter {
    constructor(options) {
      super()
      windows.push(this)
      this.options = options
      this.webContents = Object.assign(new EventEmitter(), { ipc: new EventEmitter(), debugger: new EventEmitter(),
        setWindowOpenHandler() {}, executeJavaScript: async () => {}, loadURL: async () => {} })
    }
    loadFile() {}
  }
  const web = Object.assign(new EventEmitter(), { setUserAgent: (agent) => { paths.agent = agent },
    setPermissionRequestHandler() {}, setPermissionCheckHandler() {}, webRequest: { onBeforeRequest() {} } })
  const electron = { app, BrowserWindow, dialog: {}, screen: Object.assign(new EventEmitter(), { getPrimaryDisplay: () => ({ bounds: {} }) }),
    session: { fromPartition: (name) => { partitions.push(name); return web } } }
  const folder = path.join(SHELL, path.dirname(file))
  vm.runInNewContext(source(file), {
    process: { argv: ['gamecore', ...args], platform }, __dirname: folder, console, URL, setInterval() {}, setTimeout() {},
    require: (id) => (id === 'electron' ? electron : id === '../discord/main.js' ? DISCORD
      : id === '../program.js' ? { becomeProgram: (a, name) => require('../program.js').becomeProgram(a, name, platform) }
        : require(id.startsWith('.') ? path.join(folder, id) : id)),
  })
  await new Promise((done) => setImmediate(done))
  return { paths, switches, windows, partitions }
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
      const { paths, partitions, windows, switches } = await opened(file, args, platform)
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
