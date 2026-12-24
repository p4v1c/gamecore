'use strict'
/**
 * Windows: keeps a window over the whole monitor it is on.
 *
 * The taskbar hides only behind a window that covers the entire monitor, and
 * Electron's frameless fullscreen comes back one pixel short after a round trip
 * (1920x1079). So the bounds are put back whenever they can have changed.
 */

/** A monitor that refuses must not become a resize loop. */
const MAX_CORRECTIONS = 5
const CORRECTION_WINDOW_MS = 10000

const WINDOW_EVENTS = ['show', 'resize', 'restore', 'leave-full-screen']
const DISPLAY_EVENTS = ['display-metrics-changed', 'display-added', 'display-removed']

const sameRect = (a, b) => a.x === b.x && a.y === b.y && a.width === b.width && a.height === b.height

/** `cover()` puts `win` back when it is not in place; `watch()` calls it when it may have moved. */
function createFullscreenGuard({ win, screen, now = Date.now, log = console.warn }) {
  let corrections = []

  function cover() {
    if (win.isDestroyed() || !win.isVisible()) return false
    const target = screen.getDisplayMatching(win.getBounds()).bounds
    if (sameRect(win.getBounds(), target) && win.isFullScreen()) return false
    const t = now()
    corrections = corrections.filter((at) => t - at < CORRECTION_WINDOW_MS)
    if (corrections.length >= MAX_CORRECTIONS) return false
    corrections.push(t)
    log('[fullscreen] window', JSON.stringify(win.getBounds()), 'put back on', JSON.stringify(target))
    if (!win.isFullScreen()) win.setFullScreen(true)
    win.setBounds(target)
    return true
  }

  function watch() {
    const onDisplay = () => cover()
    for (const event of WINDOW_EVENTS) win.on(event, cover)
    for (const event of DISPLAY_EVENTS) screen.on(event, onDisplay)
    win.once('closed', () => {
      for (const event of DISPLAY_EVENTS) screen.removeListener(event, onDisplay)
    })
  }

  return { cover, watch }
}

/** On Linux the window manager does it. */
function keepFullscreen({ win, screen, platform = process.platform }) {
  if (platform === 'win32') createFullscreenGuard({ win, screen }).watch()
}

module.exports = { createFullscreenGuard, keepFullscreen, MAX_CORRECTIONS, CORRECTION_WINDOW_MS }
