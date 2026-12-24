// Writes `<file>.sha256` and `<file>.sig` beside each file of a release.
//
//   node scripts/sign-release.mjs <folder>            with the key in GAMECORE_RELEASE_KEY (its PEM text)
//   node scripts/sign-release.mjs --new-key <file>    makes the owner's key, and says what to do with it
//
// An installed GameCore accepts only what a key of setup/src/signature.rs signed. What is signed is written
// there too: `statement`.
import { createHash, createPrivateKey, createPublicKey, generateKeyPairSync, sign, verify } from 'node:crypto'
import { createReadStream, readFileSync, readdirSync, writeFileSync } from 'node:fs'
import { dirname, isAbsolute, join, relative, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..')
const SOURCE = join(ROOT, 'setup/src/signature.rs')
/** What comes before the 32 bytes of a key, in the format Node reads. RFC 8410. */
const PRIVATE_PREFIX = Buffer.from('302e020100300506032b657004220420', 'hex')

/** The names installed PCs and the page of the project ask for: they can never change. */
export const ASSETS = {
  linux: ['gamecore-ota.tar.gz', 'gamecore-installer'],
  windows: ['gamecore-ota.zip', 'GameCore-Setup.exe'],
}

export const statement = (asset, sha256) => Buffer.from(`gamecore-release-v1\n${asset}\n${sha256}\n`)

export async function sha256Of(path) {
  const hash = createHash('sha256')
  for await (const piece of createReadStream(path)) hash.update(piece)
  return hash.digest('hex')
}

/** Its private half is in the source: anybody can sign with it, and no release for players accepts it. */
export function developmentKey(source = readFileSync(SOURCE, 'utf8')) {
  const seed = /DEVELOPMENT_SEED: \[u8; 32\] = \*b"([^"]{32})"/.exec(source)?.[1]
  if (!seed) throw new Error('setup/src/signature.rs has no development key')
  return createPrivateKey({ key: Buffer.concat([PRIVATE_PREFIX, Buffer.from(seed)]), format: 'der', type: 'pkcs8' })
}

const rawPublic = (key) => createPublicKey(key).export({ format: 'der', type: 'spki' }).subarray(-32)

/** The keys a release accepts, as hexadecimal digits. */
export function releaseKeys(source = readFileSync(SOURCE, 'utf8')) {
  const list = /const RELEASE_KEYS: &\[\[u8; 32\]\] = &\[([^;]*)\];/.exec(source)?.[1]
  if (list === undefined) throw new Error('RELEASE_KEYS is not where it was in setup/src/signature.rs')
  const keys = list.replace(/\/\/.*$/gm, '')
  const bytes = (keys.match(/\b(?:0x[0-9a-f]{1,2}|\d{1,3})\b/gi) ?? []).map(Number)
  if (bytes.length % 32 || /[^\s[\],0-9a-fx]/i.test(keys)) throw new Error('RELEASE_KEYS holds something else than keys of 32 bytes')
  return Array.from({ length: bytes.length / 32 }, (_, at) => Buffer.from(bytes.slice(at * 32, at * 32 + 32)).toString('hex'))
}

/** The key in `pem`, if installed versions know it: signed with another one, the release would reach nobody. */
export function releaseKey(pem, known = releaseKeys()) {
  const key = createPrivateKey(pem)
  if (key.asymmetricKeyType !== 'ed25519') throw new Error(`the key is ${key.asymmetricKeyType}, not ed25519`)
  if (!known.includes(rawPublic(key).toString('hex'))) {
    throw new Error('RELEASE_KEYS in setup/src/signature.rs does not hold this key: every PC would refuse the release')
  }
  return key
}

/** `key`: `null` leaves the file unsigned. */
export async function seal(path, asset, key) {
  const sum = await sha256Of(path)
  writeFileSync(`${path}.sha256`, `${sum}  ${asset}\n`)
  if (!key) return
  const signature = sign(null, statement(asset, sum), key)
  if (!verify(null, statement(asset, sum), createPublicKey(key), signature)) throw new Error(`the signature of ${asset} is wrong`)
  writeFileSync(`${path}.sig`, `${signature.toString('hex')}\n`)
}

/** Signs the files of both systems, and refuses a release that lacks one or holds another. */
export async function signRelease(folder, key) {
  const wanted = Object.values(ASSETS).flat().sort()
  const found = readdirSync(folder).filter((name) => !/\.(sha256|sig)$/.test(name)).sort()
  if (found.join() !== wanted.join()) throw new Error(`the release holds ${found.join(', ') || 'nothing'}, not ${wanted.join(', ')}`)
  for (const asset of wanted) {
    const path = join(folder, asset)
    // Written where it was built. A file changed on its way here must not get a true signature.
    const built = readFileSync(`${path}.sha256`, 'utf8').split(/\s/)[0]
    if (built !== await sha256Of(path)) throw new Error(`${asset} is not the file that was built`)
    await seal(path, asset, key)
  }
}

function makeKey(file) {
  const path = resolve(file)
  const fromRoot = relative(ROOT, path)
  if (!fromRoot.startsWith('..') && !isAbsolute(fromRoot)) throw new Error('keep the key out of the repository')
  const { privateKey } = generateKeyPairSync('ed25519')
  // `wx`: the key of every installed PC may be in that file already.
  writeFileSync(path, privateKey.export({ format: 'pem', type: 'pkcs8' }), { flag: 'wx', mode: 0o600 })
  const bytes = [...rawPublic(privateKey)].map((byte) => `0x${byte.toString(16).padStart(2, '0')}`).join(', ')
  console.log(`The private key is in ${path}: copy it to a safe place, nobody can make it again.
Its text is the secret GAMECORE_RELEASE_KEY of the environment "release" on GitHub.
Its public half goes in RELEASE_KEYS of setup/src/signature.rs:

    [${bytes}],
`)
}

async function main([first, file]) {
  if (first === '--new-key' && file) return makeKey(file)
  if (!first || first.startsWith('-')) throw new Error('usage: sign-release.mjs <folder> | --new-key <file>')
  const pem = process.env.GAMECORE_RELEASE_KEY
  if (!pem) throw new Error('GAMECORE_RELEASE_KEY is empty: a release nobody signed is refused by every PC')
  await signRelease(first, releaseKey(pem))
  console.log(`signed: ${Object.values(ASSETS).flat().join(', ')}`)
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  main(process.argv.slice(2)).catch((error) => {
    console.error(`sign-release: ${error.message}`)
    process.exitCode = 1
  })
}
