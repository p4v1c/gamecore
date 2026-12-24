'use strict'
const fs = require('fs')
const path = require('path')

/**
 * Linux, once: brings what the player set in the Python edition (favourites, sounds,
 * vibration).
 *
 * That edition gave Electron a file, not its folder: no package.json was read, and
 * the profile was `Electron`. Other programs started that way share it, so it is
 * only read.
 */
function bringOldStorage(appData, name) {
  const old = path.join(appData, 'Electron', 'Local Storage')
  const ours = path.join(appData, name, 'Local Storage')
  if (fs.existsSync(ours) || !fs.existsSync(old)) return
  // Renamed once whole: half a copy would be taken for the player's own.
  const partial = `${ours}.partial`
  try {
    fs.rmSync(partial, { recursive: true, force: true })
    fs.cpSync(old, partial, { recursive: true })
    fs.renameSync(partial, ours)
    console.log('[shell] favourites and sound settings brought from the previous edition')
  } catch (error) {
    console.error('[shell] the settings of the previous edition could not be brought:', error.message)
  }
}

module.exports = { bringOldStorage }
