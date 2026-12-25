// The real `browser/main.js` or `tv/main.js`, run up to its window with Electron replaced.
const { EventEmitter } = require('node:events')
const fs = require('node:fs')
const path = require('node:path')
const vm = require('node:vm')

const SHELL = path.join(__dirname, '..')
const source = (file) => fs.readFileSync(path.join(SHELL, file), 'utf8')
const settle = () => new Promise((done) => setImmediate(done))

/** A page, or the view in it: `ran` is what it was told to run, `commands` what DevTools was. */
function fakePage() {
  const page = Object.assign(new EventEmitter(), { ran: [], commands: [], ipc: new EventEmitter(),
    setWindowOpenHandler: (answer) => { page.opens = answer }, sendInputEvent() {}, loadURL: async () => {},
    executeJavaScript: async (code) => { page.ran.push(code) } })
  page.debugger = Object.assign(new EventEmitter(), { attach() {}, isAttached: () => true,
    sendCommand: async (method) => { page.commands.push(method) } })
  return page
}

/**
 * @param platform the system the program thinks it is on
 * @param fetch what the server answers
 */
async function opened(file, args, { platform = 'linux', fetch } = {}) {
  const paths = {}, switches = [], windows = [], partitions = [], timers = [], kept = [], confined = [], quits = [], awake = []
  const saved = { storage: 0, cookies: 0 }
  const app = Object.assign(new EventEmitter(), { userAgentFallback: 'Chrome/1 gamecore-electron/1.0.0 Electron/45.8.2 Safari/1',
    commandLine: { appendSwitch: (...words) => switches.push(words.join('=')) }, whenReady: async () => {}, quit: () => quits.push(0),
    getPath: (name) => `/${name}`, setName: (name) => { paths.name = name }, setPath: (key, folder) => { paths[key] = folder } })
  class BrowserWindow extends EventEmitter {
    constructor(options) {
      super()
      windows.push(Object.assign(this, { options, webContents: Object.assign(fakePage(), { session: web }), loadFile() {},
        loadURL: async (url) => { this.shown = url } }))
    }
  }
  const web = Object.assign(new EventEmitter(), { setUserAgent: (agent) => { paths.agent = agent },
    setPermissionRequestHandler: (fn) => { web.request = fn }, setPermissionCheckHandler: (fn) => { web.check = fn },
    webRequest: { onBeforeRequest: (_filter, fn) => { web.before = fn } },
    flushStorageData: () => { saved.storage += 1 }, cookies: { flushStore: async () => { saved.cookies += 1 } } })
  const dialog = {}
  const electron = { app, BrowserWindow, dialog, powerSaveBlocker: { start: (what) => awake.push(what) }, session: { fromPartition: (name) => { partitions.push(name); return web } },
    screen: Object.assign(new EventEmitter(), { getPrimaryDisplay: () => ({ bounds: {} }) }) }
  /** What `discord/main.js` gives: docs/architecture/shell.md. */
  const discord = { START: 'https://discord.com/app', isDiscord: (url) => new URL(url).host === 'discord.com',
    drive: () => () => {}, shareScreen() {}, soundFirst() {}, confine: (guest) => confined.push(guest) }
  const folder = path.join(SHELL, path.dirname(file))
  const replaced = { electron, '../discord/main.js': discord,
    '../fullscreen.js': { keepFullscreen: ({ win }) => kept.push(win) },
    '../program.js': { becomeProgram: (a, name) => require('../program.js').becomeProgram(a, name, platform) } }
  const later = (fn, ms) => timers.push({ fn, ms })
  vm.runInNewContext(source(file), {
    process: { argv: ['gamecore', ...args], platform }, __dirname: folder, console, URL, fetch,
    setInterval: later, setTimeout: later, clearInterval() {},
    require: (id) => replaced[id] ?? require(id.startsWith('.') ? path.join(folder, id) : id),
  })
  await settle()
  return { paths, switches, windows, partitions, timers, kept, confined, quits, saved, web, dialog, awake }
}

module.exports = { opened, fakePage, settle, source, SHELL }
