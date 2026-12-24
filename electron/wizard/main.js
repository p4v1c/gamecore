'use strict'
/**
 * The installer's questions, full screen. `gamecore-setup wizard` serves them on this PC and gives the
 * address: GameCore itself may not be there yet, so nothing here asks its server.
 */
const { app, BrowserWindow, powerSaveBlocker, screen } = require('electron')
const { becomeProgram } = require('../program.js')
const { keepFullscreen } = require('../fullscreen.js')
const { guard } = require('../browser/permissions.js')

const ADDRESS = process.argv.at(-1)
const HERE = new URL(ADDRESS).origin
/** Not `persist:`: nothing of an install stays in the player's folder. */
const PARTITION = 'wizard'

becomeProgram(app, 'gamecore-wizard')
// Like the interface: looking for a proxy waits for a network that may not be there.
app.commandLine.appendSwitch('no-proxy-server')
app.on('window-all-closed', () => app.quit())
app.whenReady().then(() => {
  const win = new BrowserWindow({
    ...screen.getPrimaryDisplay().bounds, show: true, fullscreen: true, frame: false, roundedCorners: false,
    backgroundColor: '#000000', autoHideMenuBar: true, webPreferences: { partition: PARTITION, spellcheck: false },
  })
  keepFullscreen({ win, screen })
  // An install is long and a pad is no activity to the system: the desktop locked itself over it, and no pad
  // opens a lock. Until this program ends.
  powerSaveBlocker.start('prevent-display-sleep')
  const page = win.webContents
  guard(page.session)
  page.setWindowOpenHandler(() => ({ action: 'deny' }))
  page.on('will-navigate', (e) => { if (new URL(e.url).origin !== HERE) e.preventDefault() })
  // No pad closes a dead window, and the wizard ends by itself once nobody asks it any more.
  page.on('render-process-gone', () => app.exit(1))
  win.loadURL(ADDRESS).catch((error) => {
    console.error('[wizard] the page did not load:', error)
    app.exit(1)
  })
})
