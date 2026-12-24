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

/** The player asked to leave: a silent server holds them no longer. */
const LEAVE_LIMIT_MS = 5000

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

/** Tells the server (`announce`), then calls `quit` once, within the limit. */
async function leaveToDesktop({ quit, announce, platform, env }) {
  if (platform === 'linux' && isConsoleSession(env)) askSession(env)
  let limit
  await Promise.race([announce(), new Promise((done) => { limit = setTimeout(done, LEAVE_LIMIT_MS) })])
  clearTimeout(limit)
  quit()
}

module.exports = { leaveToDesktop }
