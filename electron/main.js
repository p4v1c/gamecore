'use strict'
/**
 * The windows of GameCore, four programs in one: the interface, the browser
 * driven by the pad, Discord (the same browser), the TV apps. The first flags choose.
 * An address is always the last argument: on Windows Electron ends at once when
 * anything follows one.
 */
const { app } = require('electron')

const has = (flag) => process.argv.some((arg) => arg.startsWith(flag))

// Not in Electron's own error box: no pad closes it, and the TV stays on it.
process.on('uncaughtException', (error) => console.error('[shell] uncaught:', error))

try {
  require(has('--gamecore-tv=') ? './tv/main.js'
    : has('--gamecore-browser') ? './browser/main.js' : './interface/main.js')
} catch (error) {
  // No window will come: whoever started this must know, or the TV stays black.
  console.error('[shell] could not start:', error)
  app.exit(1)
}
