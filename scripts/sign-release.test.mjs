import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { createPublicKey, generateKeyPairSync, verify } from 'node:crypto'
import { mkdtempSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'
import { ASSETS, developmentKey, releaseKey, releaseKeys, seal, signRelease, statement } from './sign-release.mjs'

const ALL = Object.values(ASSETS).flat()

async function withFolder(work) {
  const folder = mkdtempSync(join(tmpdir(), 'gamecore-sign-'))
  try {
    await work(folder)
  } finally {
    rmSync(folder, { recursive: true, force: true })
  }
}

test('what is signed is what the updater checks', () => {
  const rust = readFileSync('setup/src/signature.rs', 'utf8')
  const format = /format!\("(gamecore-release-[^"]+)"\)/.exec(rust)[1]
  const expected = format.replaceAll('\\n', '\n').replace('{asset}', 'a').replace('{sha256}', 'b')
  assert.equal(statement('a', 'b').toString(), expected)
})

test('both files beside an asset are as the updater reads them', () => withFolder(async (folder) => {
  const path = join(folder, 'a.zip')
  writeFileSync(path, '')
  await seal(path, 'a.zip', developmentKey())
  const sum = 'e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855'
  assert.equal(readFileSync(`${path}.sha256`, 'utf8'), `${sum}  a.zip\n`)
  const signature = readFileSync(`${path}.sig`, 'utf8')
  assert.match(signature, /^[0-9a-f]{128}\n$/)
  assert.ok(verify(null, statement('a.zip', sum), createPublicKey(developmentKey()), Buffer.from(signature.trim(), 'hex')))
}))

test('the keys are read from the source, however they are written', () => {
  const source = (keys) => `const RELEASE_KEYS: &[[u8; 32]] = &[${keys}];`
  const bytes = Array.from({ length: 32 }, (_, at) => at * 8)
  const hex = Buffer.from(bytes).toString('hex')
  assert.deepEqual(releaseKeys(source('')), [])
  const written = `\n    // Of 2027.\n    [${bytes.map((byte) => `0x${byte.toString(16)}`).join(', ')}],\n    [${bytes.join(', ')}],\n`
  assert.deepEqual(releaseKeys(source(written)), [hex, hex])
  assert.throws(() => releaseKeys(source('[1, 2, 3]')), /32 bytes/)
  assert.throws(() => releaseKeys(source('*b"0123"')), /32 bytes|something else/)
  assert.throws(() => releaseKeys('const KEYS'), /not where it was/)
  assert.ok(Array.isArray(releaseKeys()))
})

test('a key that no PC knows signs nothing, nor does that of the source', () => {
  const { privateKey, publicKey } = generateKeyPairSync('ed25519')
  const pem = (key) => key.export({ format: 'pem', type: 'pkcs8' })
  const raw = publicKey.export({ format: 'der', type: 'spki' }).subarray(-32).toString('hex')
  assert.throws(() => releaseKey(pem(privateKey), []), /every PC would refuse/)
  assert.ok(releaseKey(pem(privateKey), [raw]))
  assert.throws(() => releaseKey(pem(developmentKey())), /every PC would refuse/)
  assert.throws(() => releaseKey(pem(generateKeyPairSync('ed448').privateKey), [raw]), /not ed25519/)
})

test('a release is signed whole, as it was built, or not at all', () => withFolder(async (folder) => {
  await assert.rejects(signRelease(folder, developmentKey()), /holds nothing/)
  for (const name of ALL) {
    writeFileSync(join(folder, name), name)
    await seal(join(folder, name), name, null)
  }
  assert.equal(readdirSync(folder).length, ALL.length * 2)
  await signRelease(folder, developmentKey())
  assert.equal(readdirSync(folder).length, ALL.length * 3)

  writeFileSync(join(folder, ALL[0]), 'changed on its way')
  await assert.rejects(signRelease(folder, developmentKey()), /not the file that was built/)
  writeFileSync(join(folder, 'extra'), '')
  await assert.rejects(signRelease(folder, developmentKey()), /extra/)
}))

test('without a key nothing is signed, and a new key replaces none', () => withFolder((folder) => {
  const start = (...words) => spawnSync(process.execPath, ['scripts/sign-release.mjs', ...words], {
    encoding: 'utf8', env: { ...process.env, GAMECORE_RELEASE_KEY: '' },
  })
  assert.match(start(folder).stderr, /GAMECORE_RELEASE_KEY is empty/)
  assert.equal(start(folder).status, 1)
  const file = join(folder, 'key.pem')
  const made = start('--new-key', file)
  assert.equal(made.status, 0, made.stderr)
  if (process.platform !== 'win32') assert.equal(statSync(file).mode & 0o777, 0o600)
  // What it prints is what the source must hold.
  const list = /\[(0x[^\]]+)\]/.exec(made.stdout)[0]
  assert.ok(releaseKey(readFileSync(file, 'utf8'), releaseKeys(`const RELEASE_KEYS: &[[u8; 32]] = &[${list}];`)))
  assert.equal(start('--new-key', file).status, 1)
  assert.match(start('--new-key', 'key.pem').stderr, /out of the repository/)
}))
