/**
 * An update replaces a bundled theme only when its `version` is newer than the
 * one on the box, to spare a theme edited in place. A change without a new
 * version therefore reaches no installed box, and nothing says so.
 * Compared with the last release; nothing to say without git or a tag.
 */
import { expect, it } from 'vitest'

// Named by variables: the project has no Node types.
const [childProcess, fs] = ['node:child_process', 'node:fs']
const { spawnSync } = await import(/* @vite-ignore */ childProcess)
const { existsSync, readdirSync, readFileSync } = await import(/* @vite-ignore */ fs)

const THEMES = '../themes'
const git = (...args: string[]) => spawnSync('git', ['-C', '..', ...args], { encoding: 'utf8' })

const described = git('describe', '--tags', '--abbrev=0')
const release: string | null = described.status === 0 ? described.stdout.trim() : null
const isNewer = (now: string, before: string) => now.localeCompare(before, 'en', { numeric: true }) > 0

// `_skeleton` too: the update carries every folder.
const themes: string[] = readdirSync(THEMES).filter((id: string) => existsSync(`${THEMES}/${id}/theme.json`))

it('knows a newer version', () => {
  expect(isNewer('1.10.0', '1.9.9')).toBe(true)
  expect(isNewer('1.9.9', '1.9.9')).toBe(false)
  expect(themes.length).toBeGreaterThanOrEqual(4)
})

it.skipIf(!release).each(themes)('%s has a newer version if it changed since the last release', (id: string) => {
  const folder = `themes/${id}`
  const before = git('show', `${release}:${folder}/theme.json`)
  if (before.status !== 0) return                    // new since then, or history is missing
  if (git('diff', '--quiet', release!, '--', folder).status !== 1) return
  const version = JSON.parse(readFileSync(`${THEMES}/${id}/theme.json`, 'utf8')).version
  expect(isNewer(version, JSON.parse(before.stdout).version)).toBe(true)
})
