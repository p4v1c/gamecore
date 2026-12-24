'use strict'
/**
 * Linux: the window of a bezel, a picture with a hole over a game that does not
 * fill the screen. The server finds and follows the game's window and says what to
 * draw; the page relays it here; the picture is drawn by the page `/overlay`.
 */

function createBezel({ BrowserWindow, bounds, pageUrl, preload }) {
  let win = null

  function make() {
    const mine = win = new BrowserWindow({
      // Not `fullscreen`: such a window lies in a layer of its own, without transparency on X11.
      ...bounds(),
      transparent: true,
      backgroundColor: '#00000000',
      frame: false,
      roundedCorners: false,
      alwaysOnTop: true,
      skipTaskbar: true,
      focusable: false,
      webPreferences: {
        preload,
        nodeIntegration: false,
        contextIsolation: true,
        // Chromium keeps the zoom by session: the interface's own would move the hole.
        partition: 'gamecore-overlay',
      },
    })
    win.setIgnoreMouseEvents(true)
    // KWin puts a fullscreen emulator above the ordinary "on top" windows.
    win.setAlwaysOnTop(true, 'screen-saver')
    win.on('closed', () => { if (win === mine) win = null })
    refit()     // what was asked at its creation, X11 makes smaller
    win.loadURL(pageUrl)
  }

  /** @param data {system_id, rect, asset, source, space}, as the page draws it */
  function show(data) {
    if (!win) make()
    const mine = win
    const page = win.webContents
    // Gone meanwhile, the game has ended.
    const send = () => { if (win === mine) page.send('overlay:show', data) }
    if (page.isLoading()) page.once('did-finish-load', send)
    else send()
  }

  /** On somebody's desktop only: their other windows are not under a bezel. */
  function follow(isActive) {
    if (isActive) win?.showInactive()
    else win?.hide()
  }

  function close() {
    win?.destroy()
    win = null
  }

  function refit() {
    win?.setBounds(bounds())
  }

  return { show, follow, close, refit }
}

function register({ app, ipcMain, screen, getWindow, sessionOwnsScreen, raiseCover, ...windows }) {
  const bezel = createBezel(windows)
  ipcMain.on('overlay:show', (_, data) => {
    bezel.show(data)
    // Between the two, it would be what the hole shows.
    getWindow()?.hide()
  })
  ipcMain.on('overlay:focus', (_, { active }) => {
    bezel.follow(!!active)
    if (active) raiseCover()
  })
  ipcMain.on('overlay:stop', () => {
    bezel.close()
    const win = getWindow()
    if (win && !sessionOwnsScreen()) win.show()
  })
  // A game that ended while the page was away: the page that comes back has no stop to relay.
  ipcMain.on('shell:session-screen', (_, { owned }) => { if (!owned) bezel.close() })
  // A TV that changes mode. `screen` does not answer before the app is ready.
  app.whenReady().then(() => {
    for (const event of ['display-metrics-changed', 'display-added', 'display-removed']) screen.on(event, bezel.refit)
  })
}

module.exports = { createBezel, register }
