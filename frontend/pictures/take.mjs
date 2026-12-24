// Pictures of every screen, without a window: the interface of `--dist` on the invented box, driven by the pad.
//
//   <electron> --ozone-platform=headless --no-sandbox frontend/pictures/take.mjs --dist frontend/dist --out <folder>
//   ... --compare <before> <after>      which pictures differ, and by how much
//
// Never on a real screen: run it without DISPLAY and WAYLAND_DISPLAY.
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { setTimeout as wait } from 'node:timers/promises'
import { fileURLToPath } from 'node:url'
import { parseArgs } from 'node:util'
import { app, BrowserWindow, nativeImage } from 'electron'
import { box, startBox } from './box.mjs'
import { walkInterface, walkStarts, walkWindows } from './screens.mjs'

const HERE = dirname(fileURLToPath(import.meta.url))
const ROOT = join(HERE, '../..')
const AFTER_PRESS_MS = 90
const SETTLE_MS = 500
const EVENTS = { up: 'dpad-up', down: 'dpad-down', left: 'dpad-left', right: 'dpad-right' }
/** A channel may differ by this much before a pixel counts: the smoothing of a moved layer. */
const TOLERANCE = 6

const { values: options, positionals } = parseArgs({
  args: process.argv.slice(process.argv.findIndex((word) => word.endsWith('take.mjs')) + 1),
  allowPositionals: true,
  options: { dist: { type: 'string' }, out: { type: 'string' }, themes: { type: 'string' }, catalog: { type: 'string' }, only: { type: 'string' }, size: { type: 'string' }, platform: { type: 'string' }, compare: { type: 'boolean' } },
})

/** The clock and chance stand still; every finite animation is at its end when a picture is taken. */
const FROZEN = `(() => {
  const now = new Date(2026, 5, 15, 21, 42).getTime(), Real = Date
  window.Date = class extends Real { constructor(...a) { a.length ? super(...a) : super(now) } static now() { return now } }
  let seed = 7
  Math.random = () => (seed = (seed * 16807) % 2147483647) / 2147483647
  window.__reseed = () => { seed = 7 }
  const buttons = Array.from({ length: 17 }, () => ({ pressed: false, touched: false, value: 0 }))
  const pad = { index: 0, id: 'Wireless Controller (STANDARD GAMEPAD Vendor: 054c Product: 0ce6)', mapping: 'standard', connected: true, timestamp: 1, buttons, axes: [0, 0, 0, 0] }
  navigator.getGamepads = () => [pad]
})()`
const STILL = `document.getAnimations().forEach((a) => {
  const { iterations } = a.effect?.getComputedTiming() ?? {}
  if (iterations === Infinity) { a.pause(); a.currentTime = 0 } else try { a.finish() } catch {}
})`

async function openPage(origin, [width, height]) {
  const window = new BrowserWindow({ width, height, show: false, frame: false, transparent: true, webPreferences: { preload: join(HERE, 'bridge.cjs'), offscreen: true, backgroundThrottling: false, contextIsolation: false } })
  const page = window.webContents
  page.setFrameRate(60)
  page.on('console-message', (event) => { if (event.level === 'error') console.log(`   page: ${event.message.slice(0, 200)}`) })
  // The page exists only once something is loaded: before that, the debugger never answers.
  await window.loadURL('about:blank')
  page.debugger.attach()
  // The screen of the browser without a window is one pixel: the page is told the size of a television.
  await page.debugger.sendCommand('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false })
  await page.debugger.sendCommand('Emulation.setDefaultBackgroundColorOverride', { color: { r: 0, g: 0, b: 0, a: 0 } })
  await page.debugger.sendCommand('Page.enable')
  await page.debugger.sendCommand('Page.addScriptToEvaluateOnNewDocument', { source: FROZEN })
  const run = (code) => page.executeJavaScript(code)
  return {
    run, window, wait,
    press: async (names) => {
      for (const name of names.split(' ')) {
        await run(`window.dispatchEvent(new CustomEvent('gp:${EVENTS[name] ?? name}', { detail: {} })); 0`)
        await wait(AFTER_PRESS_MS)
      }
    },
    load: async (address, ms) => {
      await window.loadURL(origin + address)
      await wait(ms)
    },
    tell: (name, data) => run(`window.__tell(${JSON.stringify(name)}, ${JSON.stringify(data ?? null)}); 0`),
    take: async (folder, name) => {
      await wait(SETTLE_MS)
      await run(`${STILL}; 0`)
      await wait(120)
      const { data } = await page.debugger.sendCommand('Page.captureScreenshot', { format: 'png' })
      writeFileSync(join(folder, `${name}.png`), Buffer.from(data, 'base64'))
      console.log(`   ${name}`)
      await run(`document.getAnimations().forEach((a) => { if (a.playState === 'paused') a.play() }); window.__reseed(); 0`)
    },
  }
}

async function takeAll() {
  Object.assign(box, { dist: resolve(options.dist), themes: resolve(options.themes ?? join(ROOT, 'themes')), catalog: resolve(options.catalog ?? join(ROOT, 'catalog')), platform: options.platform ?? 'windows', isBezel: options.platform === 'linux' })
  const origin = await startBox()
  const sizes = (options.size ?? '1920x1080,1280x720').split(',').map((size) => size.split('x').map(Number))
  const looks = (options.only ?? 'builtin,shelf,orbit,jelly,summer,windows').split(',')
  for (const size of sizes) for (const look of looks) {
    const folder = join(resolve(options.out), `${look}-${size[0]}`)
    mkdirSync(folder, { recursive: true })
    box.theme = ['builtin', 'windows'].includes(look) ? null : look
    const page = await openPage(origin, size)
    const steps = { ...page, take: (name) => page.take(folder, name) }
    if (look === 'windows') await walkWindows(steps)
    else {
      await walkStarts(steps)
      box.requests.length = 0
      await steps.load('/', 7500)
      console.log(`${look}: ${box.requests.filter((address) => address.startsWith('/api/')).length} requests to the server for the first screen`)
      await walkInterface(steps)
    }
    page.window.destroy()
    console.log(`${look} ${size.join('x')}: ${readdirSync(folder).length} pictures`)
  }
}

function difference(one, other) {
  const [a, b] = [one, other].map((path) => nativeImage.createFromBuffer(readFileSync(path)))
  if (a.getSize().width !== b.getSize().width || a.getSize().height !== b.getSize().height) return 1
  const [left, right] = [a.toBitmap(), b.toBitmap()]
  let changed = 0
  for (let at = 0; at < left.length; at += 4) {
    if ([0, 1, 2, 3].some((channel) => Math.abs(left[at + channel] - right[at + channel]) > TOLERANCE)) changed++
  }
  return changed / (left.length / 4)
}

function compare([before, after]) {
  let differing = 0, total = 0
  for (const path of readdirSync(before, { recursive: true }).filter((name) => name.endsWith('.png')).sort()) {
    total++
    const share = existsSync(join(after, path)) ? difference(join(before, path), join(after, path)) : 1
    if (!share) continue
    differing++
    console.log(`${path}: ${(share * 100).toFixed(3)} %`)
  }
  console.log(`${total} pictures, ${differing} differ`)
}

app.disableHardwareAcceleration()
app.commandLine.appendSwitch('mute-audio')
app.commandLine.appendSwitch('ozone-override-screen-size', '1920,1080')
app.on('window-all-closed', () => {})
// Not awaited here: the browser is only ready once this file has been read to its end.
app.whenReady()
  .then(() => (options.compare ? compare(positionals) : takeAll()))
  .then(() => app.exit(0), (error) => {
    console.error(error)
    app.exit(1)
  })
