import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'
import { FIRST_VERSION, highestTag, nextVersion, readTag } from './next-version.mjs'

// spec 11 R109
test('the next tag, with its carry', () => {
  assert.equal(nextVersion('v2.0.0'), 'v2.0.1')
  assert.equal(nextVersion('v2.0.99'), 'v2.1.0')
  assert.equal(nextVersion('v2.9.99'), 'v3.0.0')
  assert.equal(nextVersion('v1.0.182'), 'v1.1.82')
  assert.equal(nextVersion('v1.12.0'), 'v2.2.0')
})

test('no version after the last, and none after what is not one', () => {
  for (const tag of ['v99.9.99', 'v100.0.0', 'nightly', 'v2.1', '2.1.0', 'v2.1.0-rc1', '']) {
    assert.throws(() => nextVersion(tag), undefined, tag)
  }
})

test('each version is greater than the one before', () => {
  let tag = 'v2.8.95'
  for (let step = 0; step < 300; step++) {
    const next = nextVersion(tag)
    const [before, after] = [readTag(tag), readTag(next)]
    const at = after.findIndex((number, place) => number !== before[place])
    assert.ok(after[at] > before[at], `${tag} -> ${next}`)
    tag = next
  }
})

test('the first one is above the Python editions', () => {
  assert.ok(readTag(FIRST_VERSION)[0] > 1)
})

// spec 11 R110
test('the highest of two tags on one commit counts', () => {
  const folder = mkdtempSync(join(tmpdir(), 'gamecore-tags-'))
  const git = (...words) => execFileSync('git', ['-c', 'user.name=a', '-c', 'user.email=a@example.org', ...words], { cwd: folder })
  try {
    assert.throws(() => highestTag(folder), /cannot list/)
    git('init', '-q')
    git('commit', '-q', '--allow-empty', '-m', 'a')
    assert.equal(highestTag(folder), null)
    for (const tag of ['v2.0.10', 'v2.0.9', 'other']) git('tag', tag)
    assert.equal(highestTag(folder), 'v2.0.10')
    // One of another branch is not in this version.
    git('checkout', '-q', '-b', 'aside')
    git('commit', '-q', '--allow-empty', '-m', 'b')
    git('tag', 'v2.0.11')
    git('checkout', '-q', '-')
    assert.equal(highestTag(folder), 'v2.0.10')
  } finally {
    rmSync(folder, { recursive: true, force: true })
  }
})
