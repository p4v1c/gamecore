/** interface/boot-colour.js: the colour the TV starts on. */
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { test } = require('node:test')
const { bootColour } = require('../interface/boot-colour.js')
const { rig, temporaryFolder } = require('./interface-rig.cjs')

const DEFAULT = '#09090f'

/** @returns a data folder with this active theme and this manifest */
function dataFolder(t, active, manifest) {
  const folder = temporaryFolder(t)
  const theme = path.join(folder, 'config/themes/shelf')
  fs.mkdirSync(theme, { recursive: true })
  fs.writeFileSync(path.join(folder, 'config/theme.json'), active)
  if (manifest) fs.writeFileSync(path.join(theme, 'theme.json'), JSON.stringify(manifest))
  return folder
}

const SHELF = '{"active": "shelf"}'
const declaring = (background) => ({ id: 'shelf', boot: { background } })

// spec 09 R10
test('it is the one of the active theme, given to the window and to the page', (t) => {
  const r = rig({ env: { GAMECORE_DATA: dataFolder(t, SHELF, declaring('#F4F2ED')) } })
  r.context.createWindow()
  const { backgroundColor, webPreferences } = r.windows[0].options
  assert.equal(backgroundColor, '#F4F2ED')
  assert.ok(webPreferences.additionalArguments.includes('--gamecore-boot-bg=#F4F2ED'))
})

// spec 09 R10
test('anything that is not a colour is refused', (t) => {
  for (const declared of ['red; }', 'url(http://x/y)', '', 42, null, '#zzz']) {
    assert.equal(bootColour(dataFolder(t, SHELF, declaring(declared))), DEFAULT, String(declared))
  }
})

// spec 09 R10
test('a theme that says nothing, is missing or cannot be read costs the colour only', (t) => {
  assert.equal(bootColour(temporaryFolder(t)), DEFAULT)
  assert.equal(bootColour(dataFolder(t, SHELF, { id: 'shelf' })), DEFAULT)
  assert.equal(bootColour(dataFolder(t, SHELF)), DEFAULT)
  assert.equal(bootColour(dataFolder(t, '{ not json')), DEFAULT)
})

// spec 09 R10
test('an id that is a path is not followed', (t) => {
  const folder = dataFolder(t, '{"active": "../themes/shelf"}', declaring('#F4F2ED'))
  assert.equal(bootColour(folder), DEFAULT)
})
