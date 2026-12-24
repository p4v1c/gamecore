const { test } = require('node:test')
const assert = require('node:assert/strict')
const rig = require('./hud-rig.cjs')
const fs = require('node:fs')
const path = require('node:path')
const readCss = require('./css-bundle.cjs')
const contract = require('../hud-tokens.json')
const { hudTokens } = require('../interface/hud.js')

const CONNECTED = { player: 1, connected: true }

// spec 09 R31
test('missing and entirely invalid tokens preserve the original fallback', () => {
  const r = rig()
  r.say('controller', CONNECTED)
  const first = r.windows[0]
  for (const value of ['red;}</style><script>', 'url(javascript:alert(1))', '"Outfit"', '#12345', '33px', '9px;']) {
    r.say('controller', { ...CONNECTED, theme: Object.fromEntries(Object.keys(contract.tokens).map(k => [k, value])) })
    assert.equal(r.windows.at(-1).html, first.html)
    assert.equal(r.windows.at(-1).options.height, 240)
  }
  assert.match(first.html, /background:rgba\(18,18,26,0.94\)/)
  assert.match(first.html, /border-radius:14px/)
  // Read from the sofa: they were 14 and 13 px, for want of a theme's colours.
  assert.deepEqual(first.html.match(/font-size:(\d+)px/g), ['font-size:20px', 'font-size:18px'])
  assert.equal(first.options.width, 560)
})

// spec 09 R31
test('IPC tokens are allowlisted and text is escaped, even for controller names and systems', () => {
  const r = rig()
  r.say('controller', { player: '<script>', connected: true,
    unconfigured: ['</div><script>alert(1)</script>'],
    theme: { panel: '#fffdf7', font: 'Arial, sans-serif', radius: '22px', blur: '18px', text: 'url(javascript:x)', script: '<script>' } })
  const w = r.windows[0]
  assert.match(w.html, /background:#fffdf7/)
  assert.match(w.html, /font-family:Arial, sans-serif/)
  assert.match(w.html, /color:#173039/)
  assert.match(w.html, /&lt;script&gt;/)
  assert.doesNotMatch(w.html, /<script>|javascript:/)
  assert.match(w.html, /default-src 'none'/)
  assert.equal(w.options.focusable, false)
  assert.equal(w.options.alwaysOnTop, true)
  assert.equal(w.clickThrough, true)
  assert.equal(w.options.y, 140)
})

// spec 09 R32
test('each battery stage has distinct wording and its own overridable accent', () => {
  for (const stage of contract.battery) {
    const r = rig()
    r.say('battery', { level: stage.threshold, player: 1, theme: { [`battery-${stage.threshold}`]: '#abcdef' } })
    assert.match(r.windows[0].html, new RegExp(`battery at ${stage.threshold}%`))
    assert.ok(r.windows[0].html.includes(stage.message))
    assert.match(r.windows[0].html, /color:#abcdef/)
    assert.equal([...r.timers.values()][0].ms, 10000)
  }
  const r = rig()
  for (const level of [-1, 101, NaN, Infinity, '<script>']) r.say('battery', { level })
  assert.equal(r.windows.length, 0)
  r.say('battery', { level: 4 })
  r.say('battery', { level: 9 })
  assert.equal(r.windows[0].destroyed, true)
  assert.equal(r.timers.size, 1)
  assert.match(r.windows[1].html, /Battery very low/)
})

function luminance(hex) {
  const rgb = hex.slice(1, 7).match(/../g).map(v => {
    const n = parseInt(v, 16) / 255
    return n <= 0.04045 ? n / 12.92 : ((n + 0.055) / 1.055) ** 2.4
  })
  return rgb[0] * .2126 + rgb[1] * .7152 + rgb[2] * .0722
}

// spec 09 R33
test('shipped text and severity colors meet AA on their panels', () => {
  for (const name of ['orbit', 'shelf', 'summer']) {
    const css = readCss(path.join(__dirname, `../../themes/${name}/theme.css`))
    const theme = Object.fromEntries([...css.matchAll(/--gc-hud-([\w-]+):\s*([^;]+);/g)].map(m => [m[1], m[2]]))
    const tokens = hudTokens(theme)
    for (const key of ['text', 'connected', 'disconnected', 'warning', 'battery-25', 'battery-15', 'battery-10', 'battery-5']) {
      const a = luminance(tokens.panel), b = luminance(tokens[key])
      assert.ok((Math.max(a, b) + .05) / (Math.min(a, b) + .05) >= 4.5, `${name}: ${key}`)
    }
  }
})

// spec 09 R34
test('the toast never takes the focus from the game', () => {
  const r = rig()
  r.say('controller', CONNECTED)
  const w = r.windows[0]
  assert.equal(w.options.show, false, 'a window shown at creation is activated')
  assert.equal(w.options.focusable, false)
  assert.equal(w.options.skipTaskbar, true)
  assert.equal(w.clickThrough, true)
  assert.deepEqual(w.topmost, { flag: true, level: 'screen-saver' })
  w.readyToShow()
  assert.deepEqual(w.calls, ['showInactive', 'moveTop'])
})

// spec 09 R34
test('a toast replaced before it painted is not shown', () => {
  const r = rig()
  r.say('controller', CONNECTED)
  r.say('controller', { player: 1, connected: false })
  r.windows[0].readyToShow()
  assert.deepEqual(r.windows[0].calls, [])
  r.windows[1].readyToShow()
  assert.deepEqual(r.windows[1].calls, ['showInactive', 'moveTop'])
})

// spec 09 R34
test('a disk pulled out under a game is said by its name, as text', () => {
  const r = rig()
  r.say('storage', { label: '<b>GAMES' })
  assert.match(r.windows[0].html, /&lt;b&gt;GAMES was unplugged/)
  assert.match(r.windows[0].html, /Plug it back in/)
})

// spec 09 R34
test('an alert is as big as the interface the player chose', () => {
  // Settings > Display > Scale zooms the interface's page, and this is not it.
  const r = rig({ scale: () => 1.5 })
  r.say('controller', CONNECTED)
  const { width, height, x, y } = r.windows[0].options
  assert.deepEqual([width, height, x, y], [840, 360, 1920 - 840 - 36, 210])
  assert.match(r.windows[0].html, /<body style="zoom:1.5;/)
})
