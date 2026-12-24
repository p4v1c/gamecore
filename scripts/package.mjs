// `npm run package`: the release of this system, in target/package/out.
//
//   npm run package -- --version v2.0.0     the version it says it is; that of the file VERSION otherwise
//   npm run package -- --development        for a trial: signed with the public key of the source, which only
//                                           such a build accepts
//
// Every step stops at its first fault. docs/architecture/release.md says what is in a release.
import { spawnSync } from 'node:child_process'
import {
  chmodSync, copyFileSync, cpSync, createReadStream, createWriteStream, existsSync, mkdirSync,
  readFileSync, readdirSync, renameSync, rmSync, statSync, writeFileSync,
} from 'node:fs'
import { homedir } from 'node:os'
import { basename, dirname, join } from 'node:path'
import { pipeline } from 'node:stream/promises'
import { fileURLToPath } from 'node:url'
import { parseArgs } from 'node:util'
import { TRIAL_WORDS, needed, placeOf, programFiles, programs, shellProgram } from './package/contents.mjs'
import { becomeGameCore } from './package/exe-identity.mjs'
import { SDL, download } from './package/sdl.mjs'
import { readTag } from './next-version.mjs'
import { ASSETS, developmentKey, releaseKey, seal } from './sign-release.mjs'

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..')
const WORK = join(ROOT, 'target/package')
/** Windows has its own tar, which writes zips; the one of Git comes first in the path and does not. */
const TAR = process.platform === 'win32' ? join(process.env.SystemRoot ?? 'C:\\Windows', 'System32\\tar.exe') : 'tar'
/** An antivirus reads a new program before its first start. As in the updater. */
const FIRST_START_MS = 60_000

/**
 * The oldest version that can read what this one writes in the player's folder. `null`: the one before can.
 * Set it to the tag of the release that changes a format, and leave it: nobody then goes back below it.
 */
const OLDEST_READER = null

function run(program, args, options = {}) {
  const { status, error, signal } = spawnSync(program, args, { cwd: ROOT, stdio: 'inherit', ...options })
  if (status !== 0) throw new Error(`${basename(program)} ${args.join(' ')}: ${error?.message ?? signal ?? `code ${status}`}`)
}

function buildPrograms(system, isDevelopment) {
  // The panics of Rust name the files they come from: not under the name of whoever builds.
  const flags = [`--remap-path-prefix=${homedir()}=~`]
  // A new Windows lacks the C++ library, and the installer is what would bring it.
  if (system === 'windows') flags.push('-Ctarget-feature=+crt-static')
  const env = { ...process.env, CARGO_ENCODED_RUSTFLAGS: flags.join('\x1f') }
  if (system === 'linux') env.CFLAGS = `${env.CFLAGS ?? ''} -ffile-prefix-map=${homedir()}=~`
  const packages = Object.keys(programs(system)).flatMap((name) => ['-p', name])
  const features = isDevelopment ? ['--features', 'setup/development-key'] : []
  run('cargo', ['build', '--release', '--locked', ...packages, ...features], { env })
}

function buildInterface() {
  // `npm` is a `.cmd` on Windows, which only a shell starts.
  run('npm run build', [], { cwd: join(ROOT, 'frontend'), shell: true })
  // The program of Electron, checked against the sums in its package. Nothing to do when it is there.
  run(process.execPath, [join(ROOT, 'electron/node_modules/electron/install.js')])
}

/** The files git knows: nothing that lies about in a working copy goes to the players. */
export function trackedFiles(root) {
  const { status, stdout, error } = spawnSync('git', ['ls-files', '-z'], { cwd: root, encoding: 'utf8' })
  if (status !== 0) throw new Error(`git ls-files: ${error?.message ?? `code ${status}`}`)
  return stdout.split('\0').filter(Boolean)
}

function copy(from, to) {
  mkdirSync(dirname(to), { recursive: true })
  copyFileSync(from, to)
}

function addShell(root, tree, system) {
  const suffix = system === 'windows' ? '.exe' : ''
  // Before our own files, which go inside.
  cpSync(join(root, 'electron/node_modules/electron/dist'), join(tree, 'shell'), { recursive: true })
  rmSync(join(tree, 'shell/resources/default_app.asar'))
  const program = join(tree, shellProgram(system))
  renameSync(join(tree, `shell/electron${suffix}`), program)
  if (system === 'windows') {
    const exe = readFileSync(program)
    becomeGameCore(exe, readFileSync(join(root, 'install/windows/gamecore.ico')))
    writeFileSync(program, exe)
  }
}

/** Lays the release out in `tree`, from what was built in `root`. */
export function gather(root, tree, { system, version }) {
  addShell(root, tree, system)
  for (const path of trackedFiles(root)) {
    const place = placeOf(path, system)
    if (place) copy(join(root, path), join(tree, place))
  }
  cpSync(join(root, 'frontend/dist'), join(tree, 'frontend/dist'), { recursive: true })
  for (const name of programFiles(system)) copy(join(root, 'target/release', name), join(tree, 'bin', name))
  writeFileSync(join(tree, 'VERSION'), `${version}\n`)
  const entries = [...readdirSync(tree), 'release.json'].sort()
  const manifest = { version, system, entries, ...(OLDEST_READER && { oldest_reader: OLDEST_READER }) }
  writeFileSync(join(tree, 'release.json'), `${JSON.stringify(manifest, null, 2)}\n`)
}

async function addSdl(tree) {
  const archive = join(WORK, 'sdl.zip')
  for (const library of SDL) {
    writeFileSync(archive, await download(library))
    run(TAR, ['-xf', archive, '-C', join(tree, 'bin'), library.file])
  }
  rmSync(archive)
}

const filesIn = (tree) => readdirSync(tree, { recursive: true }).map((name) => name.replaceAll('\\', '/'))

/** What must not reach a player, one sentence each. */
export function faultsOf(tree, { system, isDevelopment, home = homedir() }) {
  const faults = []
  const files = filesIn(tree)
  const present = new Set(files)
  for (const name of needed(system)) if (!present.has(name)) faults.push(`${name} is missing`)
  for (const name of files) {
    // The two archives write other letters in ways the two unpackers may not agree on.
    if (/[^\x20-\x7e]/.test(name)) faults.push(`${name}: only plain letters in a name`)
  }
  const isOurs = (name) => /^bin\/./.test(name) || /^shell\/resources\/app\/./.test(name)
  for (const name of files.filter(isOurs)) {
    const path = join(tree, name)
    if (!statSync(path).isFile()) continue
    const content = readFileSync(path)
    for (const word of isDevelopment ? [] : TRIAL_WORDS) {
      if (content.includes(word)) faults.push(`${name} is a build for the trials: it holds ${word}`)
    }
    // The C compiler of Windows cannot be told to leave it out, and there it is the account of a robot.
    if (system === 'linux' && content.includes(`${home}/`)) faults.push(`${name} names the folder of whoever built it`)
  }
  return faults
}

/** The same trials as an update makes on the player's PC before it replaces anything. No window: Electron runs as Node. */
function tryPrograms(tree, system) {
  const suffix = system === 'windows' ? '.exe' : ''
  const env = { ...process.env, ELECTRON_RUN_AS_NODE: '1' }
  for (const [name, word] of [[`bin/gamecore${suffix}`, 'help'], [`bin/gamecore-setup${suffix}`, 'help'], [shellProgram(system), '--eval=0']]) {
    run(join(tree, name), [word], { cwd: tree, env, stdio: ['ignore', 'ignore', 'inherit'], timeout: FIRST_START_MS })
  }
}

/** The names at the top of `tree`, and no folder around them. */
export function pack(tree, archive, system) {
  const names = readdirSync(tree).sort()
  const isZip = system === 'windows'
  // Of nobody: the account that builds has a name.
  const options = isZip ? ['-a', '-cf'] : ['--owner=0', '--group=0', '--numeric-owner', '--sort=name', '--hard-dereference', '-czf']
  run(TAR, [...options, archive, '-C', tree, ...names])
}

/** One file that holds the release: a program that unpacks what is behind it. */
export async function makeInstaller(head, archive, installer) {
  copyFileSync(head, installer)
  await pipeline(createReadStream(archive), createWriteStream(installer, { flags: 'a' }))
  chmodSync(installer, 0o755)
}

async function main() {
  const { values } = parseArgs({ options: { version: { type: 'string' }, development: { type: 'boolean' } } })
  const system = { linux: 'linux', win32: 'windows' }[process.platform]
  if (!system || process.arch !== 'x64') throw new Error('a release is made on Linux or Windows, x86_64, for that system')
  const version = values.version ?? readFileSync(join(ROOT, 'VERSION'), 'utf8').trim()
  readTag(version)
  const isDevelopment = values.development ?? false
  const pem = process.env.GAMECORE_RELEASE_KEY
  const key = isDevelopment ? developmentKey() : pem ? releaseKey(pem) : null

  const [tree, out] = [join(WORK, 'tree'), join(WORK, 'out')]
  for (const folder of [tree, out]) {
    rmSync(folder, { recursive: true, force: true })
    mkdirSync(folder, { recursive: true })
  }
  buildPrograms(system, isDevelopment)
  buildInterface()
  gather(ROOT, tree, { system, version })
  if (system === 'windows') await addSdl(tree)
  const faults = faultsOf(tree, { system, isDevelopment })
  if (faults.length) throw new Error(`not a release:\n  ${faults.join('\n  ')}`)
  tryPrograms(tree, system)

  const [archive, installer] = ASSETS[system].map((name) => join(out, name))
  pack(tree, archive, system)
  const head = system === 'windows' ? join(tree, 'bin/gamecore-setup.exe') : join(ROOT, 'scripts/package/installer-head.sh')
  await makeInstaller(head, archive, installer)
  for (const path of [archive, installer]) {
    await seal(path, basename(path), key)
    console.log(`${path}: ${(statSync(path).size / 1e6).toFixed(1)} MB`)
  }
  const signed = isDevelopment ? 'signed for trials only' : key ? 'signed' : 'NOT SIGNED: no PC takes it as an update'
  console.log(`GameCore ${version} for ${system}, ${signed}.`)
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  main().catch((error) => {
    console.error(`package: ${error.message}`)
    process.exitCode = 1
  })
}
