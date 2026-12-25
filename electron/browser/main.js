'use strict'
/**
 * The browser driven by the pad: one full-screen window. What the pad does is in host.js.
 *
 *   --gamecore-browser [--portal-check=<url>] [address]
 *   --gamecore-browser --discord       kept on Discord, shown and hidden by the server
 */
const { app, BrowserWindow, desktopCapturer, dialog, MessageChannelMain, screen, session } = require('electron')
const path = require('path')
const { becomeProgram } = require('../program.js')
const { keepFullscreen } = require('../fullscreen.js')
const dialogs = require('./dialogs.js')
const links = require('./links.js')
const permissions = require('./permissions.js')
const pointer = require('./pointer.js')

/** The names of the profile and of its part must not change: every sign-in is in them. */
const PARTITION = 'persist:web'
const SAVE_EVERY_MS = 10000
const PORTAL_CHECK_FLAG = '--portal-check='
const ASK_PORTAL_MS = 3000
/** Time to read "Connected to the Internet". */
const CONNECTED_MS = 2500

const discord = process.argv.includes('--discord') ? require('../discord/main.js') : null
/** A Wi-Fi sign-in page (hotel, train): where to ask whether the internet is open. */
const portalCheck = process.argv.find((arg) => arg.startsWith(PORTAL_CHECK_FLAG))?.slice(PORTAL_CHECK_FLAG.length) || ''
const start = discord?.START || process.argv.find((arg) => /^https?:\/\//.test(arg)) || 'https://www.google.com/'

// The sign-in page does not take the browser's profile: that one may be frozen in the
// background, and still holds its files.
becomeProgram(app, discord ? 'gamecore-discord' : portalCheck ? 'gamecore-portal' : 'gamecore-browser')
// A call must ring before anything was pressed.
if (discord) app.commandLine.appendSwitch('autoplay-policy', 'no-user-gesture-required')

app.on('window-all-closed', () => app.quit())
app.whenReady().then(open)

function open() {
  const web = session.fromPartition(PARTITION)
  web.setUserAgent(app.userAgentFallback)
  // GameCore ends a session by killing it: a sign-in that is not on disk is lost.
  const save = () => { web.flushStorageData(); web.cookies.flushStore().catch(() => { /* asked again in 10 s */ }) }
  setInterval(save, SAVE_EVERY_MS)
  permissions.keepOffLoopback(web)
  let pressed = () => false
  permissions.guard(web, discord?.isDiscord, (url) => !!discord?.isDiscord(url) && pressed())

  const win = new BrowserWindow({
    ...screen.getPrimaryDisplay().bounds,
    fullscreen: true,
    frame: false,
    roundedCorners: false,
    // Discord starts hidden: the server shows it.
    show: !discord,
    backgroundColor: '#0b0d12',
    autoHideMenuBar: true,
    webPreferences: { webviewTag: true, contextIsolation: true },
  })
  keepFullscreen({ win, screen })

  const host = win.webContents
  const say = (text) => host.executeJavaScript(`toast(${JSON.stringify(text)}, 3000)`).catch(() => { /* closing */ })
  dialogs.forWindow({ dialog, web, window: host, say })
  const tell = discord?.drive({ app, win, save })
  discord?.soundFirst(app)
  discord?.shareScreen(web, { win, screen, desktopCapturer, MessageChannelMain })

  host.on('will-attach-webview', (_e, prefs, params) => {
    prefs.preload = path.join(__dirname, 'guest-preload.js')   // the only one a page may have
    prefs.nodeIntegration = false
    prefs.nodeIntegrationInSubFrames = true   // no Node there either: it runs the preload in frames
    prefs.contextIsolation = true
    prefs.spellcheck = false
    params.partition = PARTITION
  })
  host.on('did-attach-webview', (_e, guest) => {
    pointer.throughRouter(host, guest)
    dialogs.forPage(guest, say)
    if (!discord) return links.openHere(guest)
    pressed = links.presses(guest)
    discord.confine(guest, {
      tell,
      refused: () => say('Link not opened: this window stays on Discord'),
      // The server gives the game back, and the next opening starts afresh.
      crashed: () => app.exit(1),
    })
  })

  win.loadFile(path.join(__dirname, 'host.html'),
    { query: { start, portal: portalCheck ? '1' : '', discord: discord ? '1' : '' } })
  if (portalCheck) watchPortal(host)
}

/** Once the internet is open, says so and closes, as a phone does. */
function watchPortal(host) {
  const timer = setInterval(async () => {
    try {
      const { state } = await (await fetch(portalCheck)).json()
      if (state !== 'online') return
    } catch { return /* the server did not answer: asked again */ }
    clearInterval(timer)
    host.executeJavaScript('gcbConnected()').catch(() => { /* closing */ })
    setTimeout(() => app.quit(), CONNECTED_MS)
  }, ASK_PORTAL_MS)
}
