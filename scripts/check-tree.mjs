// The rules of the tree that no compiler knows. docs/architecture, "Budgets, files, names".
//
//   node scripts/check-tree.mjs           what is refused, and how many rules of the specs have no test
//   node scripts/check-tree.mjs --rules   those rules, one by one
import { existsSync, readFileSync, readdirSync } from 'node:fs'
import { basename, dirname, extname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..')
const CODE = new Set(['.rs', '.mjs', '.cjs', '.js', '.ts', '.tsx', '.css'])
const SKIPPED = new Set(['.git', 'target', 'node_modules', 'dist', '.sandbox', 'recordings'])

const SPLIT_ABOVE = 600
const REFUSED_ABOVE = 800
/** Tests may be half as long again. */
const TEST_FACTOR = 1.5

const EMPTY_NAMES = /^(utils?|helpers?|common|misc)$/i
const EMPTY_TYPES = /\b(?:struct|enum|trait|class|interface) (\w*(?:Manager|Impl|Helper|Utils?))\b/g
const SYSTEM_CONDITION = /cfg!?\(.*\b(?:windows|unix|target_os|target_family)\b/
/** Axum's own answer in plain text; those of `server` answer `{"detail": ...}`. */
const PLAIN_EXTRACTOR = /\bextract::(?:(?:Path|Query|Json)\b|\{[^}]*\b(?:Path|Query|Json)\b)/
/** What a feature may name of axum besides its `routes.rs`: a status, and the router it passes on. */
const AXUM_ALLOWED = /axum::(?:http::StatusCode|Router)\b/
const FREE_WRITE = /\b(?:fs::write|fs::copy|File::create|File::create_new|OpenOptions::new)\(/

const isTest = (path) => /(^|\/)tests?(\/|\.rs$)|_tests?\.rs$|\.test\./.test(path)

/** The lines of a Rust file that run in a release: without its tests at the end, its comments and its strings. */
function shippedLines(text) {
  const lines = text.split('\n')
  const end = lines.findIndex((line, at) => line === '#[cfg(test)]' && /^(pub )?mod tests/.test(lines[at + 1]))
  return lines.slice(0, end < 0 ? undefined : end)
    .map((line) => line.replace(/"(?:[^"\\]|\\.)*"/g, '""').replace(/\/\/.*$/, ''))
}

/**
 * @param {string} path from the root, with `/`
 * @returns {{refused: string[], warned: string[]}}
 */
export function checkFile(path, text) {
  const refused = [], warned = []
  const length = text.trimEnd().split('\n').length
  const factor = isTest(path) ? TEST_FACTOR : 1
  if (length > REFUSED_ABOVE * factor) refused.push(`${path}: ${length} lines, ${REFUSED_ABOVE * factor} at most`)
  else if (length > SPLIT_ABOVE * factor) warned.push(`${path}: ${length} lines: split it before adding`)

  // The interface came as it is: its names are its own.
  if (/^(frontend|themes)\//.test(path)) return { refused, warned }
  // `helper/` at the root is the name of a program.
  if (path.split('/').slice(1).some((name) => EMPTY_NAMES.test(name.split('.')[0]))) refused.push(`${path}: a name that says nothing`)
  for (const [, name] of text.matchAll(EMPTY_TYPES)) refused.push(`${path}: ${name} says nothing of what it does`)

  if (extname(path) === '.rs') refused.push(...checkRust(path, text))
  return { refused, warned }
}

function checkRust(path, text) {
  const found = []
  // The code of a pack is compiled into the server.
  const inBackend = /^(backend\/src|catalog)\//.test(path)
  const inServer = path.startsWith('backend/src/server/') || basename(path) === 'routes.rs'
  const inFoundation = path.startsWith('backend/src/foundation/')
  if (inBackend && path !== 'backend/src/server/answers.rs' && PLAIN_EXTRACTOR.test(text)) {
    found.push(`${path}: Path, Query and JsonBody come from crate::server, not from axum`)
  }
  shippedLines(text).forEach((line, index) => {
    const at = `${path}:${index + 1}`
    if (/^(backend|catalog)\//.test(path) && SYSTEM_CONDITION.test(line)) found.push(`${at}: what a system does goes in platform/`)
    // The installer's own calls (registry, services, tasks, accounts) serve nobody else: one folder of it has them.
    if (!/^(platform|setup\/src\/windows\/win32)\//.test(path) && /\bunsafe\b(?!_code)/.test(line)) found.push(`${at}: unsafe is for platform/ and setup/src/windows/win32/ only`)
    if (!inBackend || isTest(path)) return
    if (!inServer && /\baxum::/.test(line) && !AXUM_ALLOWED.test(line)) found.push(`${at}: axum stays in server/ and routes.rs`)
    if (!inFoundation && FREE_WRITE.test(line)) found.push(`${at}: files of the player are written by platform::files or a store`)
  })
  return found
}

/** `// spec 05 R12, R13` in any file, and the reasons of `untested.d/`. */
export function rulesNamed(text) {
  const found = []
  for (const [, spec, numbers] of text.matchAll(/\bspec (\d\d) (R\d+(?:, R\d+)*)/g)) {
    found.push(...numbers.split(', ').map((number) => `${spec} ${number}`))
  }
  return found
}

export function* walk(folder = '') {
  for (const entry of readdirSync(join(ROOT, folder), { withFileTypes: true })) {
    if (SKIPPED.has(entry.name)) continue
    const path = folder ? `${folder}/${entry.name}` : entry.name
    if (entry.isDirectory()) yield* walk(path)
    else if (entry.isFile() && CODE.has(extname(entry.name))) yield path
  }
}

function untestedRules(texts) {
  const rules = JSON.parse(readFileSync(join(ROOT, 'contract/rules.json'), 'utf8'))
  const known = new Set(texts.flatMap(rulesNamed))
  const reasons = join(ROOT, 'contract/untested.d')
  for (const file of existsSync(reasons) ? readdirSync(reasons).filter((name) => name.endsWith('.json')) : []) {
    const { rules: told = {} } = JSON.parse(readFileSync(join(reasons, file), 'utf8'))
    for (const [rule, why] of Object.entries(told)) if (why) known.add(rule)
  }
  const unknown = [...known].filter((rule) => !rules[rule])
  return { unknown, missing: Object.entries(rules).filter(([rule]) => !known.has(rule)) }
}

function main() {
  const refused = [], warned = [], texts = []
  for (const path of walk()) {
    const text = readFileSync(join(ROOT, path), 'utf8')
    texts.push(path.startsWith('scripts/') ? '' : text)
    const found = checkFile(path, text)
    refused.push(...found.refused)
    warned.push(...found.warned)
  }
  const { unknown, missing } = untestedRules(texts)
  refused.push(...unknown.map((rule) => `spec ${rule}: no such rule in contract/rules.json`))
  for (const line of warned) console.log(`to split  ${line}`)

  if (process.argv.includes('--rules')) for (const [rule, text] of missing) console.log(`${rule}  ${text}`)
  else console.log(`${missing.length} rules of the specs have no test and no reason: --rules shows them`)
  for (const line of refused) console.error(`refused   ${line}`)
  process.exitCode = refused.length ? 1 : 0
}

if (process.argv[1] === fileURLToPath(import.meta.url)) main()
