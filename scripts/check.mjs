// `npm run check`: everything CI runs, in the order that fails soonest. Nothing shows on the desktop.
import { spawnSync } from 'node:child_process'
import { existsSync } from 'node:fs'

const OTHER_SYSTEM = process.platform === 'win32' ? 'x86_64-unknown-linux-gnu' : 'x86_64-pc-windows-msvc'
/** Those that could reach the desktop of the person who runs it. */
const DESKTOP_VARIABLES = ['DISPLAY', 'WAYLAND_DISPLAY', 'DBUS_SESSION_BUS_ADDRESS']

const STEPS = [
  ['rules of the tree', 'node scripts/check-tree.mjs'],
  ['tests of the scripts', 'node --test scripts/*.test.mjs'],
  ['format', 'cargo fmt --check'],
  ['lints', 'cargo clippy --workspace --all-targets --features fake -- -D warnings'],
  ['lints of the release', 'cargo clippy --workspace -- -D warnings'],
  ['the other system', `cargo clippy -p platform --all-targets --features fake --target ${OTHER_SYSTEM} -- -D warnings`],
  ['tests', 'cargo test --workspace --features fake'],
  ['interface: build', 'npm run build', 'frontend'],
  // Some of them wait for a fixed time, which a busy PC does not keep.
  // Silent: what the tests print on purpose hides a real warning. Without it: `npm run test:run` in frontend/.
  ['interface: tests', 'npm run test:run -- --retry=2 --silent --reporter=dot', 'frontend'],
  ['shell: tests', 'npm test', 'electron'],
]

const env = { ...process.env }
for (const name of DESKTOP_VARIABLES) delete env[name]

for (const [name, command, folder = '.'] of STEPS) {
  if (!existsSync(`${folder}/package.json`)) continue
  console.log(`\n== ${name}: ${command}`)
  const { status } = spawnSync(command, { cwd: folder, env, stdio: 'inherit', shell: true })
  if (status !== 0) {
    console.error(`\nFailed: ${name}`)
    process.exit(1)
  }
}
console.log('\nAll is well.')
