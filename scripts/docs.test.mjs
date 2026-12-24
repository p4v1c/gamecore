import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { posix } from 'node:path'
import { test } from 'node:test'
import { trackedFiles } from './package.mjs'

const files = trackedFiles('.')
/** Git's answer, not the disk's: what is only there once built is in no fresh clone. */
const known = new Set(files.flatMap((file) => file.split('/').map((_, end, parts) => parts.slice(0, end + 1).join('/'))))
const folders = new Set(files.filter((file) => file.includes('/')).map((file) => file.split('/')[0]))

/** Files a document names although they are not here, with the reason. */
const ELSEWHERE = {
  'backend/services/gamemedia/__init__.py': 'the Python edition the theme was drawn for',
}

/** What `document` names and nobody finds: its links, and the files between backquotes. */
function deadNames(document, text) {
  const near = (path) => posix.join(posix.dirname(document), path).replace(/\/$/, '')
  const links = [...text.matchAll(/\]\(([^)\s]+)\)/g)].map(([, link]) => link.split('#')[0])
    .filter((path) => path && !/^[a-z]+:/.test(path) && !known.has(near(decodeURIComponent(path))))
  // `a/b.rs`, `a/b.rs:12` and `a/b.rs:name()`. A name with <, * or a space is a shape, not a file.
  const paths = [...text.matchAll(/`([\w.-]+(?:\/[\w.-]+)*\/[\w-]+\.\w+)(?::[\w:()-]+)?`/g)].map(([, path]) => path)
    .filter((path) => folders.has(path.split('/')[0]) && !known.has(path) && !known.has(near(path)) && !ELSEWHERE[path])
  return [...links, ...paths].map((path) => `${document}: ${path}`)
}

test('a dead name is seen, the rest is left alone', () => {
  const good = '[a](SECURITY.md#x) [b](../docs/) [c](https://x.example/y) [d](#z) `scripts/dev.mjs:12` `catalog/<id>/pack.json` `config/x.json`'
  assert.deepEqual(deadNames('docs/TESTING.md', good), [])
  const gone = '[a](gone.md) `scripts/gone.mjs` `scripts/gone.mjs:main()`'
  assert.deepEqual(deadNames('docs/TESTING.md', gone), ['gone.md', 'scripts/gone.mjs', 'scripts/gone.mjs'].map((name) => `docs/TESTING.md: ${name}`))
})

test('every file and link the documents name is there', () => {
  const documents = files.filter((file) => file.endsWith('.md'))
  assert.ok(documents.length > 20)
  assert.deepEqual(documents.flatMap((file) => deadNames(file, readFileSync(file, 'utf8'))), [])
})
