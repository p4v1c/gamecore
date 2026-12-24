'use strict'
/**
 * Power off and restart, and the window after a sleep.
 *
 * The server ends the games, then switches the PC off (`POST /api/power/...`). What
 * is here is the way out when it does not.
 */

/** Then the server is asked whether it still lives: one that writes a last save is waited for. */
const PATIENCE_MS = 8000
/** The longest save (15 s), an emulator that will not leave, and the order itself. */
const LONGEST_MS = 60000

/** @returns whether the server does it. `false`: it refused, or it hangs. */
async function serverDoes(backend, route, patience) {
  const answer = backend.tell(route, {}, LONGEST_MS)
  for (;;) {
    let timer
    const late = new Promise((done) => { timer = setTimeout(done, patience, null) })
    const done = await Promise.race([answer, late])
    clearTimeout(timer)
    if (done !== null) return done
    if (!(await backend.isReady())) return false
  }
}

/** `/f`: one program that will not close leaves the TV on a question no pad answers.
 *  An application asks without it: other programs may hold unsaved work. */
function command(what, platform, appMode) {
  if (platform === 'win32') return `shutdown ${what === 'reboot' ? '/r' : '/s'} ${appMode ? '' : '/f '}/t 0`
  const verb = what === 'reboot' ? 'reboot' : 'poweroff'
  return `sudo -n /usr/lib/gamecore/gamecore-helper ${verb} || systemctl ${verb}`
}

function registerPowerIpc({ ipcMain, exec, backend, platform, appMode = false, isDev = false, patience = PATIENCE_MS }) {
  for (const what of ['reboot', 'shutdown']) {
    ipcMain.on(`system:${what}`, async () => {
      if (await serverDoes(backend, `/api/power/${what}`, patience)) return
      // In development the server is on an invented PC, and this one is somebody's.
      if (isDev) return
      console.warn(`[power] ${what}: the server did not, it is done here`)
      exec(command(what, platform, appMode), { windowsHide: true },
        (error) => { if (error) console.error(`[power] ${what}:`, error.message) })
    })
  }
}

/** The window back in front, whole and focused: after a sleep the pad may drive nothing,
 *  and the picture may come back with parts gone black. */
function putInFront(win, isDev) {
  if (!isDev && !win.isFullScreen()) win.setFullScreen(true)
  win.show()
  win.focus()
  win.webContents.invalidate()
}

/** Not over a game. Looked up at the time of the wake. */
function wakeWindow({ getWindow, sessionOwnsScreen, isDev }) {
  const win = getWindow()
  if (!win || sessionOwnsScreen()) return null
  console.log('[power] awake: the interface comes back in front')
  putInFront(win, isDev)
  return win
}

/** Everything of this file. Windows sends no `resume` after a Modern Standby: the
 *  page asks (`shell:wake-window`) when the server says that the PC woke. */
function register({ app, ipcMain, powerMonitor, getWindow, sessionOwnsScreen, isDev, ...power }) {
  registerPowerIpc({ ipcMain, isDev, ...power })
  const access = { getWindow, sessionOwnsScreen, isDev }
  ipcMain.on('shell:wake-window', () => { wakeWindow(access) })
  // The page covers itself in black and asks the server. It needs no echo of its own request.
  app.whenReady().then(() => powerMonitor.on('resume', () => wakeWindow(access)?.webContents.send('power:resume')))
}

module.exports = { register, registerPowerIpc }
