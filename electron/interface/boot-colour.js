'use strict'
const fs = require('fs')
const path = require('path')

const DEFAULT = '#09090f'
const HEX_COLOUR = /^#[0-9a-fA-F]{3,8}$/

const readJson = (...parts) => JSON.parse(fs.readFileSync(path.join(...parts), 'utf8'))

/**
 * The colour the TV starts on: the one the active theme declares, read from disk
 * because the server is not there yet. A dark constant flashed to white at each
 * start of a theme on paper.
 *
 * It ends in a window's options and in the page: only a plain colour goes through.
 */
function bootColour(dataFolder) {
  try {
    const id = String(readJson(dataFolder, 'config', 'theme.json').active || '')
    // The name of a folder, never a way to another one.
    if (!/^[A-Za-z0-9._-]+$/.test(id)) return DEFAULT
    const declared = readJson(dataFolder, 'config', 'themes', id, 'theme.json').boot?.background
    if (typeof declared === 'string' && HEX_COLOUR.test(declared.trim())) return declared.trim()
  } catch { /* no theme, or an unreadable one, costs the colour, never the start */ }
  return DEFAULT
}

module.exports = { bootColour }
