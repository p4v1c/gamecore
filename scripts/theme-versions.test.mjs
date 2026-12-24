import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { readFileSync, readdirSync } from 'node:fs'
import { test } from 'node:test'
import { highestTag } from './next-version.mjs'

const git = (...words) => spawnSync('git', words, { encoding: 'utf8' })
const numbers = (version) => version.split('.').map(Number)
const isNewer = (now, before) => {
  const at = numbers(now).findIndex((number, place) => number !== numbers(before)[place])
  return at >= 0 && numbers(now)[at] > numbers(before)[at]
}

test('versions are compared by their numbers', () => {
  assert.ok(isNewer('1.10.0', '1.9.9'))
  assert.ok(!isNewer('1.3.0', '1.3.0'))
  assert.ok(!isNewer('1.2.9', '1.3.0'))
})

// spec 11 R99: an installed PC keeps its own copy of a theme until a newer version comes. A change without one
// would be released and never seen.
const tag = highestTag()
test('a theme changed since the last release has a newer version', { skip: tag ? false : 'no release yet' }, () => {
  for (const theme of readdirSync('themes')) {
    const { status, stderr } = git('diff', '--quiet', tag, '--', `themes/${theme}`)
    assert.ok(status === 0 || status === 1, stderr)
    const before = git('show', `${tag}:themes/${theme}/theme.json`)
    if (status === 0 || before.status !== 0) continue // the same, or a new theme
    const [now, was] = [readFileSync(`themes/${theme}/theme.json`, 'utf8'), before.stdout].map((text) => JSON.parse(text).version)
    assert.ok(isNewer(now, was), `themes/${theme} changed since ${tag}: raise its version above ${was}`)
  }
})
