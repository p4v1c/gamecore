import assert from 'node:assert/strict'
import { execFileSync, spawnSync } from 'node:child_process'
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, symlinkSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { delimiter, dirname, join } from 'node:path'
import { test } from 'node:test'
import { faultsOf, gather, makeInstaller, pack, trackedFiles } from './package.mjs'
import { needed, placeOf, programFiles } from './package/contents.mjs'
import { SDL, download } from './package/sdl.mjs'
import { becomeGameCore } from './package/exe-identity.mjs'
import { ASSETS } from './sign-release.mjs'

const RELEASE_RS = readFileSync('setup/src/release.rs', 'utf8')

function withFolder(work) {
  const folder = mkdtempSync(join(tmpdir(), 'gamecore-package-'))
  const clean = () => rmSync(folder, { recursive: true, force: true })
  return Promise.resolve().then(() => work(folder)).finally(clean)
}

function write(path, content, isProgram) {
  mkdirSync(dirname(path), { recursive: true })
  writeFileSync(path, content)
  if (isProgram) chmodSync(path, 0o755)
}

/** A repository where all is built, in small. */
function builtRepository(root, programText = 'program') {
  for (const name of ['electron', 'chrome.pak', 'resources/default_app.asar']) write(join(root, 'electron/node_modules/electron/dist', name), name)
  for (const name of programFiles('linux')) write(join(root, 'target/release', name), programText, true)
  write(join(root, 'frontend/dist/index.html'), '<html>')
  write(join(root, 'frontend/src/app.tsx'), '')
  for (const name of ['electron/main.js', 'electron/test/a.js', 'catalog/nes/pack.json', 'install/linux/a.service', 'install/windows/a.xml', 'LICENSE']) {
    write(join(root, name), name)
  }
  execFileSync('git', ['init', '-q'], { cwd: root })
  execFileSync('git', ['add', 'electron/main.js', 'electron/test', 'catalog', 'install', 'LICENSE', 'frontend/src'], { cwd: root })
  write(join(root, 'catalog/notes of the owner.txt'), 'not in git')
}

test('each tracked file goes to its place, or stays', () => {
  for (const [path, linux, windows] of [
    ['catalog/nes/pack.json', 'catalog/nes/pack.json', 'catalog/nes/pack.json'],
    ['catalog/nes/tests/fixtures/linux/one-ds4/nes.cfg', null, null],
    ['catalog/gba/pads.rs', null, null],
    ['backend/data/gamecontrollerdb.txt', 'backend/data/gamecontrollerdb.txt', 'backend/data/gamecontrollerdb.txt'],
    ['backend/src/main.rs', null, null],
    ['install/linux/gamecore.service', 'install/linux/gamecore.service', null],
    ['install/windows/gamecore.ico', null, 'install/windows/gamecore.ico'],
    ['install/Caddyfile', 'install/Caddyfile', 'install/Caddyfile'],
    ['electron/main.js', 'shell/resources/app/main.js', 'shell/resources/app/main.js'],
    ['electron/discord/test/share.test.cjs', null, null],
    ['electron/package-lock.json', null, null],
    ['frontend/src/main.tsx', null, null],
    ['docs/SECURITY.md', null, null],
    ['package.json', null, null],
  ]) {
    assert.deepEqual([placeOf(path, 'linux'), placeOf(path, 'windows')], [linux, windows], path)
  }
})

test('the folders the server reads are shipped', () => {
  const paths = readFileSync('backend/src/foundation/paths.rs', 'utf8')
  const folders = paths.split('folders! { root:')[1].split('}\n')[0]
  const read = [...folders.matchAll(/= "([^"]+)"/g)].map(([, folder]) => folder)
  assert.ok(read.includes('catalog') && read.includes('backend/data'))
  for (const folder of read.filter((folder) => folder !== 'frontend/dist')) {
    assert.equal(placeOf(`${folder}/a`, 'linux'), `${folder}/a`)
  }
})

test('no name at the top is a folder of the player', () => {
  const [, list] = /OF_THE_PLAYER: \[&str; \d+\] = \[([^\]]+)\]/.exec(RELEASE_RS)
  const ofThePlayer = new Set([...list.matchAll(/"([^"]+)"/g)].map(([, name]) => name))
  assert.ok(ofThePlayer.has('emu'))
  for (const system of ['linux', 'windows']) {
    const places = trackedFiles('.').map((path) => placeOf(path, system)).filter(Boolean)
    for (const top of new Set([...places, ...needed(system)].map((place) => place.split('/')[0]))) {
      assert.ok(!ofThePlayer.has(top.toLowerCase()), top)
    }
  }
})

test('Windows gets the libraries that read the pads, and only the ones we looked at', async (t) => {
  const programs = readFileSync('platform/src/windows/programs.rs', 'utf8')
  for (const { file, url, sha256 } of SDL) {
    assert.ok(needed('windows').includes(`bin/${file}`) && !needed('linux').includes(`bin/${file}`))
    assert.ok(programs.includes(`"${file}"`), file)
    assert.match(url, /^https:\/\/github\.com\/libsdl-org\//)
    assert.match(sha256, /^[0-9a-f]{64}$/)
  }
  t.mock.method(globalThis, 'fetch', async () => new Response('another file'))
  await assert.rejects(download(SDL[0]), /another file than the one expected/)
})

// spec 11 R112. The sources of the interface stay out: nothing is built again on the player's PC any more.
test('the updater asks for the names that are published', () => {
  assert.ok(RELEASE_RS.includes(`Os::Linux => "${ASSETS.linux[0]}"`))
  assert.ok(RELEASE_RS.includes(`Os::Windows => "${ASSETS.windows[0]}"`))
})

test('a release holds what the repository and the build give, and its own list', { skip: process.platform !== 'linux' }, () =>
  withFolder((folder) => {
    const [root, tree, archive] = ['repository', 'tree', 'a.tar.gz'].map((name) => join(folder, name))
    builtRepository(root)
    gather(root, tree, { system: 'linux', version: 'v2.0.1' })
    assert.deepEqual(faultsOf(tree, { system: 'linux', isDevelopment: false, home: '/home/player' }), [])
    const manifest = JSON.parse(readFileSync(join(tree, 'release.json'), 'utf8'))
    const entries = ['LICENSE', 'VERSION', 'bin', 'catalog', 'frontend', 'install', 'release.json', 'shell']
    assert.deepEqual(manifest, { version: 'v2.0.1', system: 'linux', entries })
    assert.deepEqual(readdirSync(tree).sort(), entries)
    assert.deepEqual(readdirSync(join(tree, 'shell')).sort(), ['GameCore', 'chrome.pak', 'resources'])
    assert.deepEqual(readdirSync(join(tree, 'shell/resources')), ['app'])
    assert.deepEqual(readdirSync(join(tree, 'shell/resources/app')), ['main.js'])
    assert.deepEqual(readdirSync(join(tree, 'catalog')), ['nes'])
    assert.deepEqual(readdirSync(join(tree, 'install')), ['linux'])

    pack(tree, archive, 'linux')
    const listed = execFileSync('tar', ['-tvzf', archive], { encoding: 'utf8' }).trim().split('\n')
    assert.ok(listed.every((line) => / 0\/0 /.test(line)), 'files of nobody')
    const names = listed.map((line) => line.split(/\s+/)[5])
    assert.ok(names.includes('VERSION') && names.every((name) => !name.startsWith('.') && !name.startsWith('/')))
  }))

test('a build for the trials, a name in a program and a missing file are refused', { skip: process.platform !== 'linux' }, () =>
  withFolder((folder) => {
    const [root, tree] = [join(folder, 'repository'), join(folder, 'tree')]
    builtRepository(root, `x gamecore-development-key-public! /home/somebody/.cargo/a.rs`)
    gather(root, tree, { system: 'linux', version: 'v2.0.1' })
    rmSync(join(tree, 'frontend/dist/index.html'))
    write(join(tree, 'catalog/jeu d\u2019\u00e9t\u00e9'), '')
    const faults = (isDevelopment) => faultsOf(tree, { system: 'linux', isDevelopment, home: '/home/somebody' }).join('\n')
    assert.match(faults(false), /frontend\/dist\/index\.html is missing/)
    assert.match(faults(false), /only plain letters/)
    assert.match(faults(false), /bin\/gamecore-setup is a build for the trials/)
    assert.match(faults(true), /bin\/gamecore names the folder/)
    assert.doesNotMatch(faults(true), /for the trials/)
  }))

test('the Linux installer unpacks itself, runs the installer in it and leaves nothing', { skip: process.platform !== 'linux' }, () =>
  withFolder(async (folder) => {
    const at = (...names) => join(folder, ...names)
    // The programs it may start, and no other: no password is asked, no window opens.
    for (const name of ['bash', 'cat', 'chmod', 'cut', 'env', 'grep', 'gzip', 'mktemp', 'realpath', 'rm', 'sed', 'tail', 'tar', 'tr', 'uname']) {
      mkdirSync(at('path'), { recursive: true })
      const found = process.env.PATH.split(delimiter).map((part) => join(part, name)).find((path) => existsSync(path))
      symlinkSync(found, at('path', name))
    }
    write(at('path/pacman'), '#!/bin/bash\n', true)
    // Root only once `pkexec` was asked.
    write(at('path/id'), '#!/bin/bash\necho "${PRETEND_ROOT:-1000}"\n', true)
    write(at('path/pkexec'), `#!/bin/bash\necho "asked: $1 $2"\ncd /\nPRETEND_ROOT=0 exec "$@"\n`, true)
    write(at('tree/bin/gamecore-setup'), '#!/bin/bash\necho "from $0"; echo "in $PWD"; echo "display ${DISPLAY:-none}"; printf "<%s>" "$@"; exit 4\n', true)
    pack(at('tree'), at('release.tar.gz'), 'linux')
    await makeInstaller('scripts/package/installer-head.sh', at('release.tar.gz'), at('gamecore-installer'))

    const start = (...words) => spawnSync('bash', [at('gamecore-installer'), ...words], {
      cwd: folder, encoding: 'utf8', input: '', env: { PATH: at('path'), XAUTHORITY: '/run/a b' },
    })
    const run = start('install', '--conf', 'my answers.conf')
    assert.equal(run.status, 4, run.stderr)
    assert.match(run.stdout, /asked: env XAUTHORITY=\/run\/a b/)
    assert.ok(run.stdout.includes(`in ${folder}\n`), 'a file named beside it is found')
    assert.ok(run.stdout.endsWith('<install><--conf><my answers.conf>'))
    const [, unpacked] = /from (\/var\/tmp\/gamecore-installer\.\w+)\//.exec(run.stdout)
    assert.ok(!existsSync(unpacked), 'it cleans up')
    assert.ok(start().stdout.endsWith('<wizard>'))

    // A download that was cut.
    const whole = readFileSync(at('gamecore-installer'))
    writeFileSync(at('gamecore-installer'), whole.subarray(0, whole.length - 40))
    const cut = start()
    assert.equal(cut.status, 1)
    assert.match(cut.stderr, /Download it again/)

    rmSync(at('path/pacman'))
    assert.match(start().stderr, /installs on Manjaro and Arch Linux only/)
  }))

/** The smallest program with an icon of two pictures and a name, laid out as Electron's. */
function smallExe() {
  const exe = Buffer.alloc(0x600)
  const [base, address] = [0x200, 0x5000]
  exe.writeUInt32LE(0x80, 0x3c)
  exe.write('PE\0\0', 0x80, 'latin1')
  exe.writeUInt16LE(1, 0x86)
  exe.write('.rsrc\0', 0x98, 'latin1')
  exe.writeUInt32LE(address, 0x98 + 12)
  exe.writeUInt32LE(base, 0x98 + 20)
  let free = 0
  const folder = (entries) => {
    const at = free
    free += 16 + entries.length * 8
    exe.writeUInt16LE(entries.length, base + at + 14)
    entries.forEach(([id, make], place) => {
      exe.writeUInt32LE(id, base + at + 16 + place * 8)
      exe.writeUInt32LE(make(), base + at + 20 + place * 8)
    })
    return at + 0x80000000
  }
  let data = 0x200
  const leaf = (bytes) => () => folder([[1033, () => {
    const at = free
    free += 16
    exe.writeUInt32LE(address + data, base + at)
    exe.writeUInt32LE(bytes.length, base + at + 4)
    bytes.copy(exe, base + data)
    data += bytes.length
    return at
  }]])
  const group = Buffer.alloc(6 + 28)
  group.writeUInt16LE(2, 4)
  group.writeUInt16LE(1, 6 + 12)
  group.writeUInt16LE(2, 20 + 12)
  folder([
    [3, () => folder([[1, leaf(Buffer.alloc(8, 1))], [2, leaf(Buffer.alloc(20, 2))]])],
    [14, () => folder([[1, leaf(group)]])],
    [16, () => folder([[1, leaf(Buffer.from('FileDescription\0Electron\0electron.exe', 'utf16le'))]])],
  ])
  return exe
}

function smallIcon(pictures) {
  const ico = [Buffer.alloc(6 + pictures.length * 16)]
  ico[0].writeUInt16LE(pictures.length, 4)
  let start = ico[0].length
  pictures.forEach(([width, bytes], at) => {
    ico[0][6 + at * 16] = width
    ico[0].writeUInt32LE(bytes.length, 6 + at * 16 + 8)
    ico[0].writeUInt32LE(start, 6 + at * 16 + 12)
    start += bytes.length
    ico.push(bytes)
  })
  return Buffer.concat(ico)
}

test('the shell of Windows gets our name and the pictures that fit', () => {
  const exe = smallExe()
  const before = exe.length
  becomeGameCore(exe, smallIcon([[16, Buffer.alloc(8, 7)], [48, Buffer.alloc(18, 8)], [0, Buffer.alloc(900, 9)]]))
  assert.equal(exe.length, before)
  const text = exe.toString('utf16le')
  assert.ok(text.includes('GameCore\0GameCore.exe') && !/electron/i.test(text))
  assert.ok(exe.includes(Buffer.alloc(8, 7)) && exe.includes(Buffer.alloc(18, 8)))
  assert.ok(!exe.includes(Buffer.alloc(9, 9)), 'the large one has no place')
  assert.throws(() => becomeGameCore(exe, smallIcon([[16, Buffer.alloc(8, 7)]])), /not Electron/)
  assert.throws(() => becomeGameCore(Buffer.alloc(0x200), smallIcon([])), /not a Windows program/)
})
