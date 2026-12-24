'use strict'
/**
 * The messages over a game: battery, controllers, a lost disk. The interface, which
 * draws its own, is hidden then.
 *
 * Names and labels come from the network (an addon, a Bluetooth device): they are
 * escaped as text, and of a theme only the values `hud-tokens.json` describes pass.
 */
const contract = require('../hud-tokens.json')

const SHOWN_MS = 10000
/** In the interface's pixels. 140: under the headers of the shipped themes. */
const WIDTH = 560, HEIGHT = 240, FROM_RIGHT = 24, FROM_TOP = 140
const WARNING = '#fbbf24'
/** The luminance above which a panel is light, and needs dark text. */
const LIGHT_PANEL = 0.45

const ENTITIES = { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }
const escapeHtml = (text) => String(text).replace(/[&<>"']/g, (c) => ENTITIES[c])

function luminance(colour) {
  const [r, g, b] = colour.slice(1, 7).match(/../g).map((pair) => {
    const n = parseInt(pair, 16) / 255
    return n <= 0.04045 ? n / 12.92 : ((n + 0.055) / 1.055) ** 2.4
  })
  return 0.2126 * r + 0.7152 * g + 0.0722 * b
}

/** What a theme may choose. A light panel gets colours that can be read on it. */
function hudTokens(theme) {
  const tokens = {}
  for (const [name, kind] of Object.entries(contract.tokens)) {
    const value = theme?.[name]
    if (typeof value === 'string' && value.length <= 160 && new RegExp(contract.patterns[kind]).test(value)) tokens[name] = value
  }
  const isLight = tokens.panel && luminance(tokens.panel) > LIGHT_PANEL
  return isLight ? { ...contract.lightDefaults, ...tokens } : tokens
}

/** @param tone the theme's token for this kind of message; `accent` when it has none */
function page({ icon, title, body, accent, tone, theme }, zoom) {
  const t = hudTokens(theme)
  const colour = t[tone] || accent
  return `<!doctype html><html><head><meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'"></head><body style="zoom:${zoom};margin:0;background:transparent;overflow:hidden;font-family:${t.font || 'sans-serif'}">
    <div style="display:flex;align-items:center;gap:14px;margin:8px;padding:14px 18px;border-radius:${t.radius || '14px'};background:${t.panel || 'rgba(18,18,26,0.94)'};backdrop-filter:blur(${t.blur || '0px'});border:1px solid ${t.border || colour};box-shadow:0 8px 32px rgba(0,0,0,0.6)">
      <div style="width:40px;height:40px;flex-shrink:0;border-radius:10px;background:${colour.length === 7 ? `${colour}33` : colour};display:flex;align-items:center;justify-content:center;color:${colour}"><svg viewBox="0 0 24 24" width="24" height="24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="${contract.icons[icon]}"/></svg></div>
      <div style="min-width:0;overflow-wrap:anywhere">
        <div style="font-size:20px;font-weight:700;color:${colour}">${escapeHtml(title)}</div>
        <div style="font-size:18px;color:${t.text || 'rgba(255,255,255,0.7)'};margin-top:3px">${escapeHtml(body)}</div>
      </div>
    </div></body></html>`
}

const nameOf = ({ who, player }) => String(who || (player ? `Controller ${player}` : 'Controller'))

function batteryMessage({ level, ...pad }) {
  if (!Number.isFinite(level) || level < 0 || level > 100) return null
  const stage = contract.battery.find(({ threshold }) => level <= threshold) || contract.battery.at(-1)
  return { icon: 'gamepad', title: `${nameOf(pad)} battery at ${Math.round(level)}%`, body: stage.message,
    accent: stage.color, tone: `battery-${stage.threshold}` }
}

function controllerMessage({ connected, label, unconfigured, autoconfigOff, ...pad }) {
  const who = nameOf(pad)
  if (!connected) return { icon: 'gamepad', title: `${who} disconnected`, body: label || '', accent: '#94a3b8', tone: 'disconnected' }
  // First, and without naming a system: one switch is off, no console is at fault.
  if (Array.isArray(autoconfigOff) && autoconfigOff.length) {
    return { icon: 'gamepad', title: `${who} was not configured`,
      body: 'Automatic controller setup is off (Settings → Controllers).', accent: WARNING, tone: 'warning' }
  }
  // Three names fill the window.
  const missing = Array.isArray(unconfigured) ? unconfigured.filter((name) => typeof name === 'string').slice(0, 3) : []
  if (missing.length) {
    return { icon: 'warning', title: `${who} is not set up for ${missing.join(', ')}`,
      body: `It works elsewhere — ${missing.length === 1 ? 'that system' : 'those systems'} will not respond to it.`,
      accent: WARNING, tone: 'warning' }
  }
  return { icon: 'gamepad', title: `${who} connected`, body: label || '', accent: '#4ade80', tone: 'connected' }
}

const storageMessage = ({ label }) => ({ icon: 'warning', title: `${label || 'The disk'} was unplugged`,
  body: 'The game runs from it and may not save. Plug it back in.', accent: '#ef4444', tone: 'battery-5' })

/** @param scale the interface's zoom (Settings > Display > Scale), which only reaches its own page */
function createHud({ BrowserWindow, screen, scale, timers = { setTimeout, clearTimeout } }) {
  let win = null
  let timer = null

  function clear() {
    timers.clearTimeout(timer)
    // Not close(), which a page can refuse.
    win?.destroy()
    win = null
  }

  function show(message) {
    clear()
    const zoom = scale()
    const px = (n) => Math.round(n * zoom)
    const { width } = screen.getPrimaryDisplay().workAreaSize
    const mine = win = new BrowserWindow({
      x: width - px(WIDTH) - px(FROM_RIGHT), y: px(FROM_TOP), width: px(WIDTH), height: px(HEIGHT),
      transparent: true, backgroundColor: '#00000000', frame: false, roundedCorners: false,
      alwaysOnTop: true, skipTaskbar: true, focusable: false, resizable: false, hasShadow: false, show: false,
      webPreferences: { nodeIntegration: false, contextIsolation: true },
    })
    // Over a borderless game and its bezel. Nothing is drawn over an exclusive
    // fullscreen one: packs ask their emulator for borderless.
    win.setAlwaysOnTop(true, 'screen-saver')
    win.setIgnoreMouseEvents(true)
    win.on('closed', () => { if (win === mine) win = null })
    // Never show(): it would take the pad from the game, and the game out of fullscreen.
    win.once('ready-to-show', () => {
      if (win !== mine) return
      win.showInactive()
      win.moveTop()
    })
    win.loadURL(`data:text/html;charset=utf-8,${encodeURIComponent(page(message, zoom))}`)
    timer = timers.setTimeout(clear, SHOWN_MS)
  }

  function register(ipcMain) {
    const messages = { battery: batteryMessage, controller: controllerMessage, storage: storageMessage }
    for (const [kind, messageOf] of Object.entries(messages)) {
      ipcMain.on(`notify:${kind}`, (_, data) => {
        const message = messageOf(data || {})
        if (message) show({ ...message, theme: data?.theme })
      })
    }
  }

  return { register }
}

module.exports = { createHud, hudTokens }
