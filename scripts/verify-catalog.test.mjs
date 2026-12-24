import assert from 'node:assert/strict'
import { test } from 'node:test'
import { installs, matches, pinned } from './verify-catalog.mjs'

test('a name is matched as the installer does', () => {
  assert.ok(matches('PPSSPP-v*-Windows-x64.zip', 'PPSSPP-v1.19.3-Windows-x64.zip'))
  assert.ok(!matches('PPSSPP-v*-Windows-x64.zip', 'PPSSPP-v1.19.3-Windows-x64.zip.sig'))
  assert.ok(!matches('a.zip', 'abzip'))
})

test('every pack is asked for, on each system it is offered on', () => {
  const found = installs('catalog').map(({ who }) => who)
  for (const who of ['nes, linux', 'nes, windows', 'ppsspp, linux', 'ppsspp, windows']) assert.ok(found.includes(who), who)
})

test('the pinned addresses of a source', () => {
  const source = 'const A: &str = "https://a.example/b/\\\n    c/d.exe";\nlet b = "https://b.example/x.7z";\nformat!("https://c.example/{x}.zip")'
  assert.deepEqual(pinned(source), ['https://a.example/b/c/d.exe', 'https://b.example/x.7z'])
})
