// The real `interface/main.js` and its modules, with Electron, the commands and the
// server replaced: no window, no process, no network.
const assert = require('node:assert/strict')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const vm = require('node:vm')

const FOLDER = path.join(__dirname, '../interface')
const MAIN = path.join(FOLDER, 'main.js')
const TV = { x: 0, y: 0, width: 3840, height: 2160 }

/** @returns a double that keeps every handler, and whose `emit` calls them */
function emitter() {
  const handlers = []
  const add = (event, fn, once) => handlers.push({ event, fn, once })
  return {
    on: (event, fn) => add(event, fn, false),
    once: (event, fn) => add(event, fn, true),
    removeListener: () => {},
    emit(event, ...args) {
      for (const handler of handlers.filter((h) => h.event === event)) {
        if (handler.once) handlers.splice(handlers.indexOf(handler), 1)
        handler.fn(...args)
      }
    },
    hears: (event) => handlers.some((h) => h.event === event),
  }
}

/**
 * @param answers what `/api/ready` says, in order; the last one stays
 * @param appData the folder of the profiles
 * @param isFirst what Electron answers to the lock of a single instance
 */
function rig({ platform = 'linux', answers = [true], env = {}, isFirst = true, appData = '/appdata' } = {}) {
  const windows = [], switches = [], asked = [], posts = [], execs = [], quits = [], exits = [], coverCalls = [], warnings = [], paths = {}
  const app = emitter(), ipc = emitter(), signals = emitter(), power = emitter()
  const readies = []
  let locks = 0

  class BrowserWindow {
    constructor(options) {
      Object.assign(this, emitter(), { options, loaded: [], calls: [], shown: options.show !== false, focused: false })
      const page = emitter()
      this.webContents = { ...page, isLoading: () => false, getZoomFactor: () => 1, invalidate() {},
        send: (channel, data) => this.calls.push(['send', channel, data]) }
      windows.push(this)
    }
    loadFile(at) { this.loaded.push({ kind: 'file', at }) }
    loadURL(at) { this.loaded.push({ kind: 'url', at }) }
    getBounds() { return TV }
    setBounds() {} setIgnoreMouseEvents() {} setAlwaysOnTop() {}
    setOpacity(opacity) { this.opacity = opacity }
    getOpacity() { return this.opacity ?? this.options.opacity ?? 1 }
    setFullScreen(on) { this.calls.push(['fullscreen', on]) }
    isFullScreen() { return true }
    isDestroyed() { return false }
    isMinimized() { return !!this.minimized }
    restore() { this.minimized = false }
    isVisible() { return this.shown }
    isFocused() { return this.focused }
    show() { this.shown = true }
    showInactive() { this.shown = true }
    hide() { this.shown = false }
    focus() { this.focused = true }
    destroy() { this.destroyed = true }
    kinds() { return this.loaded.map(({ kind }) => kind) }
    gone(reason = 'crashed') { this.webContents.emit('render-process-gone', {}, { reason }) }
    loadFailed(code = -102, isMainFrame = true) { this.webContents.emit('did-fail-load', {}, code, '', '', isMainFrame) }
  }

  const screen = { ...emitter(), getPrimaryDisplay: () => ({ bounds: TV, workAreaSize: TV }), getDisplayMatching: () => ({ bounds: TV }) }
  const electron = {
    BrowserWindow, ipcMain: ipc, powerMonitor: power, screen,
    app: Object.assign(app, {
      userAgentFallback: 'Mozilla/5.0 Chrome/1 gamecore-electron/1.0.0 Electron/45.8.2 Safari/1',
      commandLine: { appendSwitch: (...words) => switches.push(words.join('=')) },
      setName: (name) => { paths.name = name },
      setPath: (key, folder) => { paths[key] = folder },
      getPath: () => appData,
      whenReady: () => new Promise((done) => { readies.push(done) }),
      requestSingleInstanceLock: () => { locks += 1; return isFirst },
      quit: () => quits.push(0),
      exit: (code) => exits.push(code),
    }),
  }

  const stubs = { electron, path, 'child_process': { exec: (command, options) => execs.push({ command, options }) } }
  const queue = [...answers]
  // The modules' own `fetch`, as well as that of main.js.
  const fetch = async (url, init = {}) => {
    if (init.method === 'POST') {
      posts.push({ url: String(url), body: JSON.parse(init.body) })
      return { ok: true, status: 200, json: async () => ({}) }
    }
    asked.push(String(url))
    const ok = queue.length > 1 ? queue.shift() : queue[0]
    return { ok, status: ok ? 200 : 503, json: async () => ({ ready: ok }) }
  }
  globalThis.fetch = fetch
  const cover = { close: () => coverCalls.push('close'), warm: () => coverCalls.push('warm'), raise: () => coverCalls.push('raise') }
  const context = vm.createContext({
    require: (id) => {
      // Its hidden window would count as one more here.
      if (id === './cover.js') return { register: () => cover }
      return stubs[id] || (assert.ok(id.startsWith('.'), id), require(path.join(FOLDER, id)))
    },
    __dirname: FOLDER,
    process: { platform, env, argv: ['gamecore'], on: signals.on },
    console: { log() {}, warn: (text) => warnings.push(text), error() {} },
    setTimeout, clearTimeout,
  })
  vm.runInContext(fs.readFileSync(MAIN, 'utf8'), context, { filename: MAIN })
  return {
    context, windows, switches, asked, posts, execs, quits, exits, coverCalls, warnings, paths, app, power, signals,
    locks: () => locks,
    tell: (channel, data) => ipc.emit(channel, {}, data),
    hears: ipc.hears,
    start: () => readies.forEach((done) => done()),
    /** The wait for the server never gives up: ending this start is how a test does. */
    stop: () => vm.runInContext('bootGeneration += 1', context),
  }
}

/** Lets the start and its polling run. */
const settle = (ms = 60) => new Promise((done) => setTimeout(done, ms))

/** A started shell, whose page is loaded. */
async function started(options) {
  const r = rig(options)
  r.start()
  await settle()
  return r
}

const temporaryFolder = (t) => {
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'gamecore-shell-'))
  t.after(() => fs.rmSync(folder, { recursive: true }))
  return folder
}

module.exports = { rig, started, settle, temporaryFolder, TV, FOLDER }
