import assert from 'node:assert/strict'
import { test } from 'node:test'
import { checkFile, rulesNamed } from './check-tree.mjs'

const refused = (path, text) => checkFile(path, text).refused.length

test('a file too long is refused, and a test may be longer', () => {
  const lines = (count) => 'x\n'.repeat(count)
  assert.equal(refused('backend/src/a.rs', lines(800)), 0)
  assert.equal(refused('backend/src/a.rs', lines(801)), 1)
  assert.equal(checkFile('backend/src/a.rs', lines(601)).warned.length, 1)
  assert.equal(refused('backend/src/a/tests.rs', lines(1200)), 0)
  assert.equal(refused('frontend/src/a.test.ts', lines(1201)), 1)
})

test('what a system does stays in platform', () => {
  const line = '#[cfg(windows)]\nfn a() {}\n'
  assert.equal(refused('backend/src/a.rs', line), 1)
  assert.equal(refused('platform/src/lib.rs', line), 0)
  assert.equal(refused('setup/src/lib.rs', line), 0)
  assert.equal(refused('setup/src/lib.rs', 'unsafe { a() }'), 1)
  assert.equal(refused('setup/src/windows/steps.rs', 'unsafe { a() }'), 1)
  assert.equal(refused('setup/src/windows/win32/registry.rs', 'unsafe { a() }'), 0)
  assert.equal(refused('backend/src/lib.rs', '#![forbid(unsafe_code)]'), 0)
})

test('the code of a pack has the rules of the server', () => {
  assert.equal(refused('catalog/gba/pads.rs', 'if cfg!(windows) {}'), 1)
  assert.equal(refused('catalog/gba/pads.rs', 'unsafe { a() }'), 1)
  assert.equal(refused('catalog/gba/pads.rs', 'fs::write(path, bytes)?;'), 1)
  assert.equal(refused('catalog/gba/hooks_tests.rs', 'fs::write(path, bytes)?;'), 0)
  assert.equal(refused('catalog/gba/pads.rs', 'x\n'.repeat(801)), 1)
})

test('axum and free writes have their places', () => {
  assert.equal(refused('backend/src/media/routes.rs', 'use axum::Json;'), 0)
  assert.equal(refused('backend/src/media/covers.rs', 'use axum::Json;'), 1)
  assert.equal(refused('backend/src/media/covers.rs', 'use axum::http::StatusCode;'), 0)
  assert.equal(refused('backend/src/media/covers.rs', 'fs::write(path, bytes)?;'), 1)
  assert.equal(refused('backend/src/foundation/download.rs', 'File::create(path)?;'), 0)
  assert.equal(refused('backend/src/media/covers.rs', '// fs::write(x)\n#[cfg(test)]\nmod tests {\n fs::write(a, b);\n}'), 0)
})

test('a request is read by our own extractors', () => {
  assert.equal(refused('backend/src/media/routes.rs', 'use axum::{\n    extract::{\n        Path, State,\n    },\n};'), 1)
  assert.equal(refused('backend/src/media/routes.rs', 'use axum::extract::Query;'), 1)
  assert.equal(refused('backend/src/media/routes.rs', 'use axum::extract::State;\nuse crate::server::Path;'), 0)
})

test('names that say nothing', () => {
  assert.equal(refused('backend/src/utils.rs', ''), 1)
  assert.equal(refused('backend/src/common/a.rs', ''), 1)
  assert.equal(refused('backend/src/a.rs', `pub struct Save${'Manager'};`), 1)
  assert.equal(refused('backend/src/a.rs', 'pub struct SaveKey;'), 0)
})

test('the rules a test names', () => {
  assert.deepEqual(rulesNamed('// spec 05 R12, R13\n/// Spec 08 §1.1\n// spec 01 R2'), ['05 R12', '05 R13', '01 R2'])
})
