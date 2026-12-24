'use strict'
/**
 * `window.gamecore`: all that the pages may ask of the shell. The interface also runs
 * in a plain browser, without it. The names are a contract with the interface:
 * docs/architecture/shell.md.
 */
const { contextBridge, ipcRenderer, webFrame } = require('electron')

const BOOT_COLOUR = '--gamecore-boot-bg='
const bootColour = process.argv.find((arg) => arg.startsWith(BOOT_COLOUR))?.slice(BOOT_COLOUR.length) || null

const send = (channel) => (data) => ipcRenderer.send(channel, data || {})
const order = (channel) => () => ipcRenderer.send(channel)
/** Each returns its unsubscribe: the cover's window is used for many launches. */
const listen = (channel) => (callback) => {
  const heard = (_, data) => callback(data || {})
  ipcRenderer.on(channel, heard)
  return () => { ipcRenderer.removeListener(channel, heard) }
}

contextBridge.exposeInMainWorld('gamecore', {
  /** The colour the window already has, or null. */
  bootBackground: bootColour,
  /** An application on a desktop, not the console of this PC. */
  appMode: process.argv.includes('--gamecore-app'),
  /** Once, when there is something worth looking at (frontend/src/lib/boot.ts). */
  bootReady: send('boot:ready'),
  /** Settings > Display > Scale. Limited here too: any other factor is an interface nobody can use. */
  setUiScale: (factor) => {
    const n = Number(factor)
    if (n >= 0.5 && n <= 2) webFrame.setZoomFactor(n)
  },

  reboot: order('system:reboot'),
  shutdown: order('system:shutdown'),
  quit: order('system:quit'),

  /** Whether a game has the screen, from the same value that takes the pad away from the page. */
  sessionScreen: (owned) => ipcRenderer.send('shell:session-screen', { owned: !!owned }),
  /** After a sleep. */
  onResume: listen('power:resume'),
  /** The server says that the PC woke: Windows itself is silent after a Modern Standby. */
  wakeWindow: order('shell:wake-window'),

  // Messages over a game, where the interface is hidden.
  batteryToast: send('notify:battery'),
  controllerToast: send('notify:controller'),
  storageToast: send('notify:storage'),

  coverShow: send('cover:show'),
  coverHide: order('cover:hide'),
  coverFill: order('cover:fill'),
  // For the page `/cover`.
  onCoverGame: listen('cover:game'),
  onCoverLeave: listen('cover:leave'),
  onCoverReset: listen('cover:reset'),

  // Bezels, relayed from the server. Nothing listens on Windows.
  overlayShow: send('overlay:show'),
  overlayFocus: (active) => ipcRenderer.send('overlay:focus', { active: !!active }),
  overlayStop: order('overlay:stop'),
  // For the page `/overlay`.
  onOverlayShow: listen('overlay:show'),
})

// The pointer hides until the mouse moves, and again after a while without a move.
const POINTER_IDLE_MS = 5000
const POINTER_IDLE = 'gc-cursor-idle'

window.addEventListener('DOMContentLoaded', () => {
  const style = document.createElement('style')
  style.textContent = `html.${POINTER_IDLE}, html.${POINTER_IDLE} * { cursor: none !important; }`
  document.head.appendChild(style)
  const { classList } = document.documentElement
  const hide = () => classList.add(POINTER_IDLE)
  let timer = null
  let last = null
  hide()
  window.addEventListener('mousemove', ({ screenX, screenY }) => {
    // A window that appears under a still pointer is sent a move too.
    const isStill = !last || (last.screenX === screenX && last.screenY === screenY)
    last = { screenX, screenY }
    if (isStill) return
    classList.remove(POINTER_IDLE)
    clearTimeout(timer)
    timer = setTimeout(hide, POINTER_IDLE_MS)
  }, { passive: true })
})
