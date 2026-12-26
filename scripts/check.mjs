// `npm run check`: everything CI runs, in the order that fails soonest. Nothing shows on the desktop.
import { spawn } from 'node:child_process'
import { existsSync } from 'node:fs'

const OTHER_SYSTEM = process.platform === 'win32' ? 'x86_64-unknown-linux-gnu' : 'x86_64-pc-windows-msvc'
/** Those that could reach the desktop of the person who runs it. */
const DESKTOP_VARIABLES = ['DISPLAY', 'WAYLAND_DISPLAY', 'DBUS_SESSION_BUS_ADDRESS']

const STEPS = [
  ['rules of the tree', 'node scripts/check-tree.mjs'],
  ['tests of the scripts', 'node --test scripts/*.test.mjs'],
  ['format', 'cargo fmt --check'],
  ['format of the packs', 'node scripts/format-packs.mjs --check'],
  ['lints', 'cargo clippy --workspace --all-targets --features fake -- -D warnings'],
  ['lints of the release', 'cargo clippy --workspace -- -D warnings'],
  ['the other system', `cargo clippy -p platform --all-targets --features fake --target ${OTHER_SYSTEM} -- -D warnings`],
  ['tests', 'cargo test --workspace --features fake --no-fail-fast -- --quiet'],
  ['interface: build', 'npm run build', 'frontend'],
  // Some of them wait for a fixed time, which a busy PC does not keep.
  // Silent: what the tests print on purpose hides a real warning. Without it: `npm run test:run` in frontend/.
  ['interface: tests', 'npm run test:run -- --silent', 'frontend'],
  ['shell: tests', 'npm test', 'electron'],
]

const env = { ...process.env }
for (const name of DESKTOP_VARIABLES) delete env[name]

/** Shown as it comes. `end`: its last words, on GitHub only: elsewhere the command keeps the terminal and its colours. */
function run(command, folder) {
  const isKept = Boolean(process.env.GITHUB_ACTIONS)
  const child = spawn(command, { cwd: folder, env, stdio: isKept ? ['inherit', 'pipe', 'pipe'] : 'inherit', shell: true })
  let end = ''
  for (const [from, to] of isKept ? [[child.stdout, process.stdout], [child.stderr, process.stderr]] : []) {
    from.setEncoding('utf8').on('data', (text) => {
      to.write(text)
      end = (end + text).slice(-200_000)
    })
  }
  return new Promise((done) => child.on('close', (status) => done({ status, end })))
}

/** What failed among the tests of Rust or of Node, else the last lines. One message of GitHub holds 64 KiB, `%0A` for each line. */
function asAnnotation(end) {
  const plain = end.replace(/\x1b\[[0-9;]*m/g, '')
  const failures = plain.match(/^failures:\r?\n[\s\S]*?^test result: FAILED.*$/gm) ?? plain.match(/^not ok [\s\S]*?^ {2}\.\.\.$/gm)
  const words = failures ? failures.join('\n') : plain.split('\n').slice(-80).join('\n')
  return words.slice(-20_000).replaceAll('%', '%25').replaceAll('\r', '').replaceAll('\n', '%0A')
}

for (const [name, command, folder = '.'] of STEPS) {
  if (!existsSync(`${folder}/package.json`)) continue
  console.log(`\n== ${name}: ${command}`)
  const { status, end } = await run(command, folder)
  if (status !== 0) {
    console.error(`\nFailed: ${name}`)
    // The log of a run asks for an account of GitHub; an annotation is on its public page.
    if (process.env.GITHUB_ACTIONS) console.log(`::error title=${name}::${asAnnotation(end)}`)
    process.exit(1)
  }
}
console.log('\nAll is well.')
