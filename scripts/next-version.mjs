// The tag of the next release: the highest one before it, plus one.
//
//   node scripts/next-version.mjs            after the highest tag HEAD contains
//   node scripts/next-version.mjs v2.0.99    after that one: v2.1.0
//
// Major to 99, minor to 9, patch to 99, each carried into the one above: a version stays readable on a TV.
import { spawnSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'

/** Above every release of both Python editions, or a PC that comes from one would never see an update. */
export const FIRST_VERSION = 'v2.0.0'
const HIGHEST_MAJOR = 99
const TAG = /^v(\d+)\.(\d+)\.(\d+)$/

/** Strict: an installed PC reads whatever GitHub says, but this one names a tag that is about to exist. */
export function readTag(tag) {
  const numbers = TAG.exec(tag.trim())?.slice(1).map(Number)
  if (!numbers) throw new Error(`not a version: '${tag}'`)
  return numbers
}

export function nextVersion(previous) {
  const [major, minor, patch] = readTag(previous)
  // One number holds all three. A tag above the limits is carried, and that alone is a step forward.
  const isWithin = minor <= 9 && patch <= 99
  const count = major * 1000 + minor * 100 + patch + (isWithin ? 1 : 0)
  if (count >= (HIGHEST_MAJOR + 1) * 1000) throw new Error(`there is no version after ${previous}`)
  return `v${Math.floor(count / 1000)}.${Math.floor(count / 100) % 10}.${count % 100}`
}

/** `null`: no release yet. Not `git describe`, which names either of two tags on one commit. */
export function highestTag(folder = '.') {
  const git = spawnSync('git', ['tag', '--merged', 'HEAD', '--sort=-v:refname', '--list', 'v*'], { cwd: folder, encoding: 'utf8' })
  // No answer is not "no release": the first version would be given a second time.
  if (git.status !== 0) throw new Error(`git cannot list the tags: ${git.error?.message ?? git.stderr}`)
  return git.stdout.split('\n')[0] || null
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const previous = process.argv[2] ?? highestTag()
  console.log(previous ? nextVersion(previous) : FIRST_VERSION)
}
