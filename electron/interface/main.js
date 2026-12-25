'use strict'
/**
 * The interface: one window over the whole TV, its start, and what the page asks of it.
 *
 * It never starts the server: the session does, and a second one fought for the port.
 */
const { app, BrowserWindow, ipcMain, powerMonitor, screen } = require('electron')
const { exec } = require('child_process')
const path = require('path')
const { becomeProgram } = require('../program.js')
const { keepFullscreen } = require('../fullscreen.js')
const { createBackend } = require('./backend.js')
const { bootColour } = require('./boot-colour.js')
const { leaveToDesktop } = require('./desktop.js')
const { bringOldStorage } = require('./old-storage.js')

const { platform, env } = process
const IS_WINDOWS = platform === 'win32'
/** A program somebody opened on their desktop, which closes like one. */
const APP_MODE = env.GAMECORE_CONSOLE_MODE === '0'
/** `npm run dev -- --shell`: the page of the development server, in an ordinary window. */
const DEV_PAGE = env.GAMECORE_URL
const IS_DEV = !!DEV_PAGE
const PAGE = DEV_PAGE || `http://127.0.0.1:${env.GAMECORE_BACKEND_PORT || '8765'}`
const DATA = env.GAMECORE_DATA || env.GAMECORE_PATH || path.join(__dirname, '../..')
const PRELOAD = path.join(__dirname, 'preload.js')
const BOOT_PAGE = path.join(__dirname, 'boot.html')

becomeProgram(app, 'gamecore-electron', platform)
if (!IS_WINDOWS) bringOldStorage(app.getPath('appData'), 'gamecore-electron')
// Per-pixel transparency on X11: the cover, the messages and the bezels.
if (!IS_WINDOWS) app.commandLine.appendSwitch('enable-transparent-visuals')
// A pad's button is no "user gesture" for Chromium: the interface would stay silent.
app.commandLine.appendSwitch('autoplay-policy', 'no-user-gesture-required')
// Everything loaded here is on this machine. Looking for a proxy waited for the
// Wi-Fi: 2 min 14 of black screen at a start.
app.commandLine.appendSwitch('no-proxy-server')

/** Windows: a page that is loaded has not drawn yet, and a window shown before is grey. With files seen for
 *  the first time the picture came 6 s after the page in a VM: this is only for one that never comes. */
const FIRST_PICTURE_MS = 60_000
/** Windows: from `ready-to-show` to the picture on the screen. Without it the TV was grey for 0.2 s. */
const ON_SCREEN_MS = 500
/** A page replaced by the next one, not a failure. */
const ERR_ABORTED = -3

const backend = createBackend(PAGE)

let mainWindow = null
/** Leaving is a decision: the menu, a signal, the end of the Windows session. Any
 *  other loss of the window is a fault, and `recover` builds it again. */
let quitting = false
/** While a game has the screen, nothing here may show the main window. Told by the
 *  page, from the same value that takes the pad away from it. */
let sessionOwnsScreen = false

// ---------- the window ----------

function createWindow() {
  const colour = bootColour(DATA)
  mainWindow = new BrowserWindow({
    ...(IS_DEV ? { width: 1280, height: 720 } : {
      ...screen.getPrimaryDisplay().bounds, fullscreen: true, kiosk: true, frame: false, roundedCorners: false,
    }),
    // Windows paints a hidden fullscreen window white when it is shown: there it is
    // shown at once, and seen from its first picture on. Linux shows it then.
    show: IS_WINDOWS && !sessionOwnsScreen,
    ...(IS_WINDOWS ? { opacity: 0 } : {}),
    autoHideMenuBar: true,
    // The boot page is transparent: the colour is decided here only.
    backgroundColor: colour,
    webPreferences: {
      preload: PRELOAD,
      nodeIntegration: false,
      contextIsolation: true,
      // As arguments: a message would come after the page's first picture.
      additionalArguments: [`--gamecore-boot-bg=${colour}`, ...(APP_MODE ? ['--gamecore-app'] : [])],
      // Hidden behind a game, it still passes the server's news on to the messages.
      backgroundThrottling: false,
    },
  })
  const win = mainWindow
  // From disk, before anything is waited for: the desktop used to show meanwhile.
  win.loadFile(BOOT_PAGE)
  const reveal = () => {
    if (win.isDestroyed()) return
    if (IS_WINDOWS) win.setOpacity(1)
    else if (!sessionOwnsScreen) win.show()
  }
  win.once('ready-to-show', () => { if (IS_WINDOWS) setTimeout(reveal, ON_SCREEN_MS); else reveal() })
  // Never a window that is there and cannot be seen.
  if (IS_WINDOWS) win.webContents.once('did-finish-load', () => setTimeout(() => {
    if (win.isDestroyed() || win.getOpacity() > 0) return
    console.warn(`[boot] no first picture ${FIRST_PICTURE_MS} ms after the page: the window is shown anyway`)
    reveal()
  }, FIRST_PICTURE_MS))
  if (!IS_DEV) keepFullscreen({ win, screen, platform })

  // A page that died leaves its last picture on the TV.
  win.webContents.on('render-process-gone', (_e, { reason }) => recover(`the page is gone (${reason})`))
  win.webContents.on('did-fail-load', (_e, code, _text, _url, isMainFrame) => {
    if (isMainFrame && code !== ERR_ABORTED) recover(`the page did not load (${code})`)
  })
  win.on('close', () => { if ((APP_MODE || IS_DEV) && !quitting) quitToDesktop() })
  // Not `window-all-closed`: the cover's hidden window outlives this one.
  win.on('closed', () => {
    mainWindow = null
    recover('the main window is gone')
  })
  // Windows signs out: what closes next is no fault.
  win.on('session-end', () => { quitting = true })
}

/** The screen the interface is on, for what lies over the game: it opens there too. */
function interfaceBounds() {
  const { bounds } = mainWindow ? screen.getDisplayMatching(mainWindow.getBounds()) : screen.getPrimaryDisplay()
  // On X11 Chromium makes a window of exactly the screen's size one pixel smaller, and
  // the game shows along two edges.
  return IS_WINDOWS ? bounds : { ...bounds, width: bounds.width + 1, height: bounds.height + 1 }
}

// ---------- the start ----------

// Each step is a fact: the server answered, the page said it is ready. No timer
// moves it on: an interface over a server that is not there is an empty home.
const BOOT = { STARTING: 'STARTING', WAITING_BACKEND: 'WAITING_BACKEND', LOADING_UI: 'LOADING_UI',
  PRESENTABLE: 'PRESENTABLE', RUNNING: 'RUNNING', RECOVERING: 'RECOVERING' }
let bootState = BOOT.STARTING
/** Which start this is: what answers an older one decides nothing. */
let bootGeneration = 0
let bootStartedAt = Date.now()

const POLL_MS = 250
/** After this the log says that the server is silent, and it is asked less often. */
const PATIENCE_MS = 20000
const SLOW_POLL_MS = 2000

function setBootState(next) {
  if (bootState === next) return
  bootState = next
  console.log(`[boot] ${next} (+${Date.now() - bootStartedAt}ms)`)
}

/** As long as it takes. @returns false when another start took over */
async function waitForBackend(generation) {
  setBootState(BOOT.WAITING_BACKEND)
  while (generation === bootGeneration && !quitting) {
    if (await backend.isReady()) return generation === bootGeneration
    const isSlow = Date.now() - bootStartedAt > PATIENCE_MS
    if (isSlow) setBootState(BOOT.RECOVERING)
    await new Promise((done) => setTimeout(done, isSlow ? SLOW_POLL_MS : POLL_MS))
  }
  return false
}

/** The boot page, then the interface in the same window: a second one would be one more to stack and focus. */
async function boot() {
  const generation = ++bootGeneration
  bootStartedAt = Date.now()
  setBootState(BOOT.STARTING)
  if (mainWindow) mainWindow.loadFile(BOOT_PAGE)
  else createWindow()
  if (!await waitForBackend(generation) || !mainWindow) return
  // A start is a return from the desktop as often as the start of the PC.
  backend.tell('/api/standby/desktop', { active: false })
  setBootState(BOOT.LOADING_UI)
  mainWindow.loadURL(PAGE)
}

const REBUILD_LIMIT = 3
const REBUILD_WINDOW_MS = 10_000
let rebuilds = []

/** A fault took the interface away: start again, but not for ever. */
function recover(fault) {
  if (quitting) return
  cover.close()     // the page that would take it down is gone
  const now = Date.now()
  rebuilds = rebuilds.filter((at) => now - at < REBUILD_WINDOW_MS)
  if (rebuilds.length >= REBUILD_LIMIT) {
    console.error(`[boot] ${fault}, once too often in ${REBUILD_WINDOW_MS / 1000}s: stopping`)
    // Not quit(): its code 0 means "the player leaves", and nothing would start us again.
    quitting = true
    app.exit(1)
    return
  }
  rebuilds.push(now)
  console.error(`[boot] ${fault}: starting over`)
  boot()
}

// ---------- what the page says ----------

ipcMain.on('boot:ready', (_, report) => {
  if (bootState === BOOT.RUNNING) return
  console.log('[boot] the interface is ready', JSON.stringify(report?.steps ?? {}))
  // Not earlier: the server was not there to give its page.
  cover.warm()
  setBootState(BOOT.PRESENTABLE)
  setBootState(BOOT.RUNNING)
  if (!sessionOwnsScreen) backend.askForThePad()    // started from the desktop, that is in front
})

ipcMain.on('shell:session-screen', (_, { owned }) => {
  sessionOwnsScreen = !!owned
  if (!mainWindow || mainWindow.isVisible() !== sessionOwnsScreen) return
  if (sessionOwnsScreen) {
    // Hidden, it keeps the pad on Windows when it had it.
    const hadThePad = mainWindow.isFocused()
    mainWindow.hide()
    if (hadThePad) backend.askForThePad()
  } else {
    mainWindow.show()
    mainWindow.focus()
    backend.askForThePad()
  }
})

const windows = { BrowserWindow, screen, preload: PRELOAD, bounds: interfaceBounds, platform }
const mainWindowAccess = { getWindow: () => mainWindow, sessionOwnsScreen: () => sessionOwnsScreen }

require('./hud.js').createHud({ BrowserWindow, screen,
  scale: () => mainWindow?.webContents.getZoomFactor() ?? 1 }).register(ipcMain)
require('./power.js').register({ app, ipcMain, exec, powerMonitor, backend, platform,
  appMode: APP_MODE, isDev: IS_DEV, ...mainWindowAccess })
const cover = require('./cover.js').register({ ...windows, app, ipcMain, pageUrl: `${PAGE}/cover` })
if (!IS_WINDOWS) {
  require('./bezel.js').register({ ...windows, ...mainWindowAccess, app, ipcMain, pageUrl: `${PAGE}/overlay`,
    raiseCover: () => cover.raise() })
}

// ---------- the end ----------

function quitToDesktop() {
  quitting = true
  leaveToDesktop({ quit: () => app.quit(), backend, platform, env })
}
ipcMain.on('system:quit', quitToDesktop)

/** Opened a second time from the menu: the first one comes to the front. */
function isFirstOfItsKind() {
  // A console has one supervisor. A second start would end with code 0 there, "the player leaves".
  if (!APP_MODE) return true
  if (!app.requestSingleInstanceLock()) return false
  app.on('second-instance', () => {
    if (!mainWindow || sessionOwnsScreen) return
    if (mainWindow.isMinimized()) mainWindow.restore()
    mainWindow.show()
    mainWindow.focus()
    backend.askForThePad()
  })
  return true
}

if (isFirstOfItsKind()) app.whenReady().then(boot)
else app.quit()

// Without a handler Electron quits, with code 0, when a window goes away.
app.on('window-all-closed', () => { if (quitting) app.quit() })
app.on('before-quit', () => { quitting = true })
// `quitting` first: closing its windows would look like a fault, and a stop took
// systemd its 90 s. Windows sends SIGINT and SIGHUP only.
for (const signal of ['SIGTERM', 'SIGINT', 'SIGHUP']) {
  process.on(signal, () => {
    console.log(`[shell] ${signal}: leaving`)
    quitting = true
    app.quit()
  })
}
