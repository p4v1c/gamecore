'use strict'
/**
 * What `--discord` adds to the browser: one window that the server shows and hides
 * (backend/src/discord/), so that a call outlives the trip back to the game. Orders are lines
 * on a loopback connection; its end means that the server is gone.
 *
 * Electron is handed in, so that the tests can load this without it.
 */
const { execFile } = require('child_process')
const net = require('net')
const path = require('path')
const readline = require('readline')
const pipewire = require('./pipewire-sound.js')
const recorded = require('./recorded-sound.js')

// Discord sends a box that is not signed in from here to its login page.
const START = 'https://discord.com/app'
// What Chromium asks for its own audio threads.
const SOUND_PRIORITY = '8'
const SOUND_CHECK_MS = 2000

function isDiscord(url) {
  try {
    const { protocol, hostname } = new URL(url)
    return protocol === 'https:' && (hostname === 'discord.com' || hostname.endsWith('.discord.com'))
  } catch { return false }
}

/** 'in' or 'out', from the page Discord is on; null when it does not say. */
function account(url) {
  if (!isDiscord(url)) return null
  const { pathname } = new URL(url)
  if (pathname.startsWith('/channels')) return 'in'
  return /^\/(login|register)\b/.test(pathname) ? 'out' : null
}

/** The server's end of the line: it knows this process by the token it gave it. */
function connect(env = process.env) {
  const link = net.connect(Number(env.GAMECORE_DISCORD_PORT), '127.0.0.1')
  link.write(`${env.GAMECORE_DISCORD_TOKEN}\n`)
  delete env.GAMECORE_DISCORD_TOKEN    // nothing this process starts needs it
  return link
}

function drive({ app, win, save, link = connect() }) {
  let quitting = false
  const tell = (...words) => link.write(`${words.join(' ')}\n`)

  app.on('before-quit', () => { quitting = true })
  // Hidden, never closed: closing would end the call. The server does the hiding,
  // because it is the one that knows about the game underneath.
  win.on('close', (e) => {
    if (quitting) return
    e.preventDefault()
    tell('close')
  })
  // Options + Share, held: the page resolves this promise (browser/host.js, leave()).
  const awaitLeave = () => win.webContents
    .executeJavaScript('new Promise((done) => { window.gcbLeave = done })')
    .then(() => { tell('close'); awaitLeave() })
    .catch(() => { /* the page is gone; the next load asks again */ })
  win.webContents.on('did-finish-load', awaitLeave)
  const orders = readline.createInterface({ input: link })
  // A server that was killed is an error on both, which nobody hearing would
  // turn into a dialog on the TV. 'close' follows, and ends it here.
  for (const end of [link, orders]) end.on('error', () => {})
  orders.on('line', (order) => {
    if (order === 'show') { win.show(); win.focus(); tell('shown') }
    else if (order === 'hide') win.hide()
  })
  link.on('close', () => {
    // `exit`, not `quit`: Discord in a call answers a quit with "are you sure?".
    quitting = true
    save()
    app.exit(0)
  })
  return tell
}

/** Keep the view on Discord: any other page in it would end the call. */
function confine(guest, { tell, refused, crashed }) {
  const moved = (_e, url) => { const now = account(url); if (now) tell('account', now) }
  guest.on('did-navigate', moved)
  guest.on('did-navigate-in-page', moved)
  // Frames are left alone: captchas and video embeds live on other sites.
  const stay = (e, url) => {
    if (e.isMainFrame === false || isDiscord(url)) return
    e.preventDefault()
    refused()
  }
  guest.on('will-navigate', stay)
  guest.on('will-redirect', stay)
  guest.setWindowOpenHandler(() => { refused(); return { action: 'deny' } })
  guest.on('render-process-gone', crashed)
}

/**
 * Linux: Chromium asks for real time for the thread that decodes the call, not for the one
 * that hands it to PulseAudio, and the voices broke up behind a busy game. Its later threads
 * inherit it. Without the right (platform/src/linux/processes.rs), chrt fails and nothing changes.
 */
function soundFirst(app, { platform = process.platform, run = execFile } = {}) {
  if (platform !== 'linux') return
  let raised = 0
  setInterval(() => {
    // It starts with the first sound, and again after a crash.
    const pid = app.getAppMetrics().find((p) => p.serviceName === 'audio.mojom.AudioService')?.pid
    if (!pid || pid === raised) return
    raised = pid
    run('chrt', ['--rr', '--all-tasks', '--pid', SOUND_PRIORITY, String(pid)], () => {})
  }, SOUND_CHECK_MS)
}

/** How the sound of a share is made here; page-sound.js, in the page, makes the same choice. */
function soundOfThisPc({ platform = process.platform, MessageChannelMain }) {
  if (platform !== 'linux') return recorded.shareSound({ command: process.env.GAMECORE_DISCORD_SOUND, MessageChannelMain })
  return pipewire.shareSound(() => require('electron').app.getAppMetrics().map((p) => p.pid))
}

/**
 * What a page that may share the screen gets (browser/permissions.js): all of it, so
 * the game is seen. No pad could answer a picker.
 *
 * The sound comes another way; here it only has to be ready.
 */
function shareScreen(session, { win, screen, desktopCapturer, MessageChannelMain, startSound = soundOfThisPc({ MessageChannelMain }) }) {
  session.registerPreloadScript({ type: 'frame', filePath: path.join(__dirname, 'page-sound.js') })
  session.setDisplayMediaRequestHandler(async (request, answer) => {
    const { id } = screen.getDisplayMatching(win.getBounds())
    const screens = await desktopCapturer.getSources({ types: ['screen'], thumbnailSize: { width: 0, height: 0 } }).catch(() => [])
    const video = screens.find((s) => s.display_id === String(id)) || screens[0]
    if (video && request.audioRequested) await startSound(request.frame).catch((error) => console.error('[discord] shared without sound:', error))
    answer(video ? { video } : null)
  })
}

module.exports = { START, isDiscord, account, connect, drive, confine, shareScreen, soundFirst }
