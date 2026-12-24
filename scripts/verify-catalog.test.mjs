import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { test } from 'node:test'
import { PROVIDERS, installs, isServed, matches, pinned, pinnedSources } from './verify-catalog.mjs'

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
  const source = 'const A: &str = "https://a.example/b/\\\n    c/d.exe";\nlet b = "https://b.example/x.7z";\nformat!("https://c.example/{x}.zip")' +
    '\n#[cfg(test)]\nmod tests {\n    const C: &str = "https://d.example/y.zip";\n}'
  assert.deepEqual(pinned(source), ['https://a.example/b/c/d.exe', 'https://b.example/x.7z'])
})

test('the sources that pin a download are found, wherever they are', () => {
  assert.ok(pinnedSources().some(([file]) => file === 'backend/src/media/sources/launchbox/build.rs'))
  assert.ok(pinnedSources().every(([file]) => !/tests/.test(file)))
})

test('each way a pack can be installed is known', () => {
  const [, variants] = readFileSync('backend/src/packs/pack/install.rs', 'utf8').match(/pub enum Install \{\n(.*?)\n\}/s)
  const names = [...variants.matchAll(/^    ([A-Z]\w*) \{/gm)].map(([, name]) => name.replace(/\B[A-Z]/g, '-$&').toLowerCase())
  assert.ok(names.includes('github-asset'))
  assert.deepEqual(names.filter((name) => !PROVIDERS[name]), [])
})

test('a page in the place of an archive is not the archive', async (t) => {
  const answers = {
    '/emu.7z': '<!doctype html>This page has moved', '/good.7z': Buffer.from('377abcaf271c0004', 'hex'),
    '/good.zip': 'PK\x03\x04', '/short.exe': 'M', '/notes.txt': 'anything',
  }
  const server = createServer(({ url }, answer) => (answers[url] ? answer.end(answers[url]) : answer.writeHead(404).end()))
  await new Promise((listening) => server.listen(0, '127.0.0.1', listening))
  t.after(() => server.close())
  const at = (path) => isServed(`http://127.0.0.1:${server.address().port}${path}`)
  for (const path of ['/good.7z', '/good.zip', '/notes.txt']) await at(path)
  await assert.rejects(at('/emu.7z'), /no longer/)
  await assert.rejects(at('/short.exe'), /no longer/)
  await assert.rejects(at('/gone.zip'), /404/)
})
