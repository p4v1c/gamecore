import assert from 'node:assert/strict'
import { readFileSync, readdirSync } from 'node:fs'
import { test } from 'node:test'
import { trackedFiles } from './package.mjs'
import { placeOf } from './package/contents.mjs'

const FOLDER = '.github/workflows'
const read = (name) => readFileSync(`${FOLDER}/${name}`, 'utf8')
const release = read('release.yml')
const trigger = release.split('\non:\n')[1].split('\nconcurrency:')[0]
const job = (name) => release.split(`\n  ${name}:\n`)[1].split(/\n  \w+:\n/)[0]

// spec 11 R111
test('releases come from pushes to main only', () => {
  assert.match(trigger, /^  push:\n    branches: \[main\]\n    paths:/)
  assert.doesNotMatch(trigger, /workflow_dispatch|tags:|pull_request|schedule/)
  assert.ok(job('version').includes("if: github.event_name == 'push' && github.ref == 'refs/heads/main'"))
})

test('two pushes in a row queue', () => {
  assert.ok(release.includes('concurrency:\n  group: release\n  cancel-in-progress: false'))
})

test('nothing is published before the checks and both builds have passed', () => {
  assert.ok(job('checks').includes('uses: ./.github/workflows/ci.yml'))
  assert.ok(read('ci.yml').includes('workflow_call:'))
  assert.ok(job('version').includes('needs: checks'))
  assert.ok(job('package').includes('needs: version'))
  assert.ok(job('publish').includes('needs: [version, package]'))
  for (const name of readdirSync(FOLDER)) assert.doesNotMatch(read(name), /^\s*continue-on-error/m, name)
  assert.doesNotMatch(release, /always\(\)|failure\(\)|!cancelled/)
})

test('only the job that publishes may write, and only its signing step sees the key', () => {
  assert.equal(release.split('contents: write').length, 2)
  assert.ok(job('publish').includes('contents: write') && job('publish').includes('environment: release'))
  assert.equal(release.split('secrets.').length, 2)
  assert.ok(job('publish').includes('run: node scripts/sign-release.mjs release'))
})

test('each change of what is shipped makes a release', () => {
  const paths = [...trigger.matchAll(/- '([^']+)'/g)].map(([, path]) => path)
  const isWatched = (file) => paths.some((path) => (path.endsWith('/**') ? file.startsWith(path.slice(0, -2)) : file === path))
  const sources = /^(backend|platform|setup|helper)\/(src|Cargo)|^frontend\/src\/|^Cargo\.|^rust-toolchain/
  const shipped = trackedFiles('.').filter((file) => sources.test(file) || placeOf(file, 'linux') || placeOf(file, 'windows'))
  assert.ok(shipped.length > 100)
  assert.deepEqual(shipped.filter((file) => !isWatched(file)), [])
  assert.ok(!isWatched('docs/TESTING.md') && !isWatched('contract/requests.json'), 'the rest makes none')
})

test('an action is named by its commit: a tag can be moved', () => {
  for (const name of readdirSync(FOLDER)) {
    for (const [, action] of read(name).matchAll(/uses: (\S+)/g)) {
      assert.match(action, /^\.\/|^actions\/[\w-]+@[0-9a-f]{40}$/, `${name}: ${action}`)
    }
  }
})
