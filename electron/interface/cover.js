'use strict'
/**
 * The launch cover: one window over the emulator while a game loads.
 *
 * The server says when (`game:loading`, then `game:ready`) and the page relays it.
 * `/cover` draws the game's art and fades itself; this file owns the window. Not
 * focusable, so the emulator under it keeps the keyboard and the pads.
 *
 * Made hidden once the interface is up, and used again: made at the launch, it spent
 * a second loading while the emulator showed its own window.
 */

/** The page's leave (LaunchCover/launchCover.css): art to black, black to the game, one picture more. */
const FADE_MS = 950
/** Past the server's own limit: a lost `game:ready` must not hide a running game for good. */
const SAFETY_MS = 15000
const DEFAULT_TIMEOUT_S = 90
/** Windows: how long an emulator that is topmost too (GLFW, older SDL) may lie above. */
const KEEP_MS = 100
/** What is under the window shows until the page has its art, which may come from the
 *  internet. Then the page's own ground takes over. */
const CLEAR = '#00000000'
const GROUND = '#09090f'

function createCover({ BrowserWindow, bounds, pageUrl, preload, platform,
                       setTimer = setTimeout, clearTimer = clearTimeout }) {
  let win = null
  let loaded = false
  let queued = null     // the game to send once the page has loaded
  let up = false
  let safety = null
  let leaving = null
  let keeping = null

  function make() {
    const mine = win = new BrowserWindow({
      // Not `fullscreen`: such a window lies in a layer of its own, under a fullscreen emulator.
      ...bounds(),
      frame: false,
      roundedCorners: false,
      transparent: true,
      backgroundColor: CLEAR,
      alwaysOnTop: true,
      skipTaskbar: true,
      focusable: false,
      show: false,
      webPreferences: {
        preload,
        nodeIntegration: false,
        contextIsolation: true,
        // Chromium keeps the zoom by session: Display > Scale must not zoom this page.
        partition: 'gamecore-overlay',
        // Hidden until a launch, it must be ready to paint at once.
        backgroundThrottling: false,
      },
    })
    // On Windows the page hides the pointer, which is the emulator's own when the mouse goes through.
    if (platform !== 'win32') win.setIgnoreMouseEvents(true)
    loaded = false
    const page = win.webContents
    page.once('did-finish-load', () => {
      if (win !== mine) return
      loaded = true
      if (queued) send('cover:game', queued)
      queued = null
    })
    // A page that failed (the server was starting again) or died would never get its
    // game. The next launch makes it again.
    const drop = () => {
      if (win !== mine) return
      forget()
      mine.destroy()
    }
    page.on('did-fail-load', (_e, code, _text, _url, isMainFrame) => {
      if (isMainFrame && code !== -3) drop()   // -3: replaced by the next one
    })
    page.on('render-process-gone', drop)
    win.on('closed', () => { if (win === mine) forget() })
    win.loadURL(pageUrl)
  }

  function stopTimers() {
    for (const timer of [safety, leaving, keeping]) clearTimer(timer)
    safety = leaving = keeping = null
  }

  function forget() {
    stopTimers()
    win = null
    up = false
  }

  function send(channel, data) {
    win.webContents.send(channel, data)
  }

  /** The page cleared and the window hidden, ready for the next launch. */
  function close() {
    stopTimers()
    if (!up) return
    up = false
    win.setBackgroundColor(CLEAR)
    send('cover:reset')
    win.hide()
  }

  function show({ system_id = '', game_key = '', timeout_s } = {}) {
    close()
    if (!win) make()
    win.setBounds(bounds())
    const game = { system: system_id, rom: game_key }
    if (loaded) send('cover:game', game)
    else queued = game
    // At once: the page is transparent until its art is there, and the launch
    // ceremony shows until then.
    win.setAlwaysOnTop(true, 'screen-saver')
    win.showInactive()
    up = true
    const seconds = Number(timeout_s) > 0 ? Number(timeout_s) : DEFAULT_TIMEOUT_S
    safety = setTimer(close, seconds * 1000 + SAFETY_MS)
    if (platform === 'win32') keeping = setTimer(keepOnTop, KEEP_MS)
  }

  /** The launch ceremony is over: from here on a clear window shows the emulator. */
  function fill() {
    if (up && !leaving) win.setBackgroundColor(GROUND)
  }

  function hide() {
    if (!up || leaving) return
    win.setBackgroundColor(CLEAR)
    send('cover:leave')
    leaving = setTimer(close, FADE_MS)
  }

  /** Over the others. Never once down: on Windows moveTop() shows a hidden window. */
  function raise() {
    if (up) win.moveTop()
  }

  function keepOnTop() {
    raise()
    keeping = setTimer(keepOnTop, KEEP_MS)
  }

  return { show, hide, close, fill, raise, warm: () => { if (!win) make() }, isOpen: () => up, window: () => win }
}

function register({ app, ipcMain, ...windows }) {
  const cover = createCover(windows)
  ipcMain.on('cover:show', (_, data) => cover.show(data))
  ipcMain.on('cover:hide', cover.hide)
  ipcMain.on('cover:fill', cover.fill)
  // The interface back on the screen: no game is loading under us any more.
  ipcMain.on('shell:session-screen', (_, { owned }) => (owned ? cover.fill() : cover.close()))
  // A bezel and the messages come later, at the same level.
  app.on('browser-window-created', (_, created) => {
    if (!cover.isOpen() || created === cover.window()) return
    cover.raise()
    created.once('show', cover.raise)
  })
  return cover
}

module.exports = { createCover, register, FADE_MS, GROUND, KEEP_MS, SAFETY_MS }
