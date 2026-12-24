'use strict'
/**
 * The windows of GameCore, five programs in one: the interface, the browser
 * driven by the pad, Discord (the same browser), the TV apps, the installer's
 * questions. The first flags choose, or the installer's address.
 * An address is always the last argument: on Windows Electron ends at once when
 * anything follows one.
 */
const { app } = require('electron')

const has = (flag) => process.argv.some((arg) => arg.startsWith(flag))
/** The address `gamecore-setup wizard` gives, good once. */
const isWizard = /^http:\/\/127\.0\.0\.1:\d+\/\?token=/.test(process.argv.at(-1))

// Not in Electron's own error box: no pad closes it, and the TV stays on it.
process.on('uncaughtException', (error) => console.error('[shell] uncaught:', error))

try {
  require(has('--gamecore-tv=') ? './tv/main.js'
    : has('--gamecore-browser') ? './browser/main.js'
      : isWizard ? './wizard/main.js' : './interface/main.js')
} catch (error) {
  // No window will come: whoever started this must know, or the TV stays black.
  console.error('[shell] could not start:', error)
  app.exit(1)
}
