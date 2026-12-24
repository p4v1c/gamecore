'use strict'
/**
 * TV mode (`--gamecore-tv=<app>`): a site's own television app, full screen and
 * driven by the pad. One profile per app, so the player stays signed in.
 */
const { app, BrowserWindow, screen, session } = require('electron')
const path = require('path')
const { becomeProgram } = require('../program.js')
const { keepFullscreen } = require('../fullscreen.js')
const permissions = require('../browser/permissions.js')

const APPS = {
  // YouTube serves its TV app to televisions only: this is a Samsung's user agent.
  youtube: {
    label: 'YouTube',
    url: 'https://www.youtube.com/tv',
    userAgent: 'Mozilla/5.0 (SMART-TV; Linux; Tizen 6.0) AppleWebKit/538.1 (KHTML, like Gecko) Version/6.0 TV Safari/538.1',
    keys: true,           // it reads a remote's keys, so the pad is turned into keys
    stays: /^https:\/\/([\w-]+\.)*(youtube|google)\.com\//,
  },
  // Twitch's TV app reads the pad itself: with keys too, each press would count twice.
  twitch: {
    label: 'Twitch',
    url: 'https://web.tv.twitch.tv/',
    keys: false,
    stays: /^https:\/\/([\w-]+\.)*twitch\.tv\//,
  },
}
const FLAG = '--gamecore-tv='
/** The sign-ins are in it: its name must not change. */
const PARTITION = 'persist:tv'
const KEYS = new Set(['Up', 'Down', 'Left', 'Right', 'Return', 'Escape', 'MediaPlayPause'])
const SAVE_EVERY_MS = 10000
const RETRY_MS = 3000
const ERR_ABORTED = -3    // a page replaced by the next one, not a failure

const name = (process.argv.find((a) => a.startsWith(FLAG)) || '').slice(FLAG.length)
const spec = Object.hasOwn(APPS, name) ? APPS[name] : null
if (spec) start()
else { console.error(`tv: unknown app "${name}"`); app.exit(2) }

function start() {
  becomeProgram(app, `gamecore-${name}`)
  if (spec.userAgent) app.userAgentFallback = spec.userAgent
  app.commandLine.appendSwitch('autoplay-policy', 'no-user-gesture-required')
  app.on('window-all-closed', () => app.quit())
  app.whenReady().then(open)
}

function open() {
  const web = session.fromPartition(PARTITION)
  web.setUserAgent(app.userAgentFallback)
  permissions.guard(web)
  permissions.keepOffLoopback(web)
  web.on('will-download', (e) => e.preventDefault())   // no pad can answer a save dialog
  const win = new BrowserWindow({
    ...screen.getPrimaryDisplay().bounds, show: true, fullscreen: true, frame: false, roundedCorners: false,
    backgroundColor: '#000000', autoHideMenuBar: true,
    webPreferences: { preload: path.join(__dirname, 'preload.js'), partition: PARTITION, spellcheck: false },
  })
  keepFullscreen({ win, screen })
  confine(win.webContents)
  if (spec.keys) {
    win.webContents.ipc.on('tv:key', (_e, keyCode, type) => {
      if (KEYS.has(keyCode)) win.webContents.sendInputEvent({ type: type === 'keyUp' ? 'keyUp' : 'keyDown', keyCode })
    })
  }
  // GameCore ends a session by killing its processes: what is not on disk is lost.
  setInterval(() => { web.flushStorageData(); web.cookies.flushStore().catch(() => {}) }, SAVE_EVERY_MS)
  keepLoaded(win.webContents, web)
}

/** The app and nothing else: no other site, no second window, no question left on screen. */
function confine(page) {
  page.setWindowOpenHandler(() => ({ action: 'deny' }))
  const stay = (e) => { if (e.isMainFrame !== false && !spec.stays.test(e.url)) e.preventDefault() }
  page.on('will-navigate', stay)
  page.on('will-redirect', stay)
  // A TV page may veto its own closing; nobody could answer the question.
  page.on('will-prevent-unload', (e) => e.preventDefault())
  page.on('render-process-gone', () => app.exit(1))    // the session ends, the library comes back
  page.on('dom-ready', () => page.insertCSS('* { cursor: none !important }').catch(() => {}))
}

/** Load the app; without a network, say so and try again until it answers. */
function keepLoaded(page, web) {
  const load = (url) => page.loadURL(url).catch(() => { /* did-fail-load answers */ })
  const retry = async () => {
    try { await web.fetch(spec.url, { method: 'HEAD' }) } catch { setTimeout(retry, RETRY_MS); return }
    load(spec.url)
  }
  page.on('did-fail-load', (_e, code, _text, _url, isMainFrame) => {
    if (!isMainFrame || code === ERR_ABORTED) return
    load(`data:text/html;charset=utf-8,${encodeURIComponent(unreachable())}`)
    setTimeout(retry, RETRY_MS)
  })
  load(spec.url)
}

const unreachable = () => '<body style="background:#000;color:#ccc;font:48px sans-serif;height:90vh;'
  + `display:grid;place-items:center">${spec.label} cannot be reached. Trying again…</body>`
