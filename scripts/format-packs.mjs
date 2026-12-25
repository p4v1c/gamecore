// The Rust code of the packs: cargo fmt does not see it, a build script names it.
//
//   node scripts/format-packs.mjs           formats it
//   node scripts/format-packs.mjs --check   says what is not
import { spawnSync } from 'node:child_process'
import { walk } from './check-tree.mjs'

const files = [...walk('catalog')].filter((path) => path.endsWith('.rs'))
if (files.length) {
  const { status } = spawnSync('rustfmt', ['--edition', '2024', '--config-path', 'rustfmt.toml', ...process.argv.slice(2), ...files], { stdio: 'inherit' })
  process.exitCode = status ?? 1
}
