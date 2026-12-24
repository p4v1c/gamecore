'use strict'
const path = require('path')

/**
 * Makes this process the program `name`, before Electron is ready.
 *
 * Its profile is `<appData>/<name>`. The names are those of the Python editions
 * and never change, or every sign-in is lost. Two programs never share one: the
 * second loses what it saves.
 */
function becomeProgram(app, name, platform = process.platform) {
  app.setName(name)
  app.setPath('userData', path.join(app.getPath('appData'), name))
  if (platform === 'win32') {
    // Settings > Display > Scale, or the pad's zoom, is the only zoom. Windows' own
    // scaling (150 % on most 4K TVs) would multiply it.
    app.commandLine.appendSwitch('high-dpi-support', '1')
    app.commandLine.appendSwitch('force-device-scale-factor', '1')
  }
  // Google and others refuse their normal pages to "Electron/x".
  app.userAgentFallback = app.userAgentFallback.replace(/\s(Electron|gamecore[\w-]*)\/\S+/gi, '')
}

module.exports = { becomeProgram }
