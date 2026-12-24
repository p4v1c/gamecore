'use strict'
/**
 * Power menu > Desktop: gives the screen back to the desktop, by ending.
 *
 * Whoever started this process opens the desktop, never this process: on Windows
 * `gamecore-session` reads the exit code 0; on Linux the console's session reads the
 * note left here, once its units are stopped. Done from here, inside a unit that
 * systemd was taking down, the change of session was lost every time.
 */
const fs = require('fs')
const path = require('path')
const { serverDoes } = require('./backend.js')

/** The player asked to leave: a server that is silent for so long must show that it lives. */
const PATIENCE_MS = 5000

/** Set from several places, "gamecore" in one and "GameCore" in another. */
function isConsoleSession(env) {
  return ['DESKTOP_SESSION', 'XDG_SESSION_DESKTOP', 'XDG_CURRENT_DESKTOP']
    .some((name) => (env[name] || '').split(':').some((word) => word.trim().toLowerCase() === 'gamecore'))
}

/** `<XDG_RUNTIME_DIR>/gamecore/leave-to-desktop`: read and removed by the session. */
function askSession(env) {
  try {
    const folder = path.join(env.XDG_RUNTIME_DIR, 'gamecore')
    fs.mkdirSync(folder, { recursive: true, mode: 0o700 })
    fs.writeFileSync(path.join(folder, 'leave-to-desktop'), `${new Date().toISOString()}\n`)
  } catch (error) {
    console.error('[shell] the session was not asked for the desktop:', error.message)
  }
}

/** Calls `quit` once the server has answered: on a Linux console it closes the games first, and
 *  what still writes its save then ends with the session. The idle timers are the desktop's too. */
async function leaveToDesktop({ quit, backend, platform, env, patience = PATIENCE_MS }) {
  if (platform === 'linux' && isConsoleSession(env)) askSession(env)
  await serverDoes(backend, '/api/standby/desktop', { active: true }, patience)
  quit()
}

module.exports = { leaveToDesktop }
