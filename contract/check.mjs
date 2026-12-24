// Is the contract complete, and does it hold nothing of a person?   node contract/check.mjs
import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs'
import { hostname, userInfo } from 'node:os'
import { dirname, join, relative } from 'node:path'
import { fileURLToPath } from 'node:url'

const HERE = dirname(fileURLToPath(import.meta.url))
const SYSTEMS = ['linux', 'windows']
/** Routes that only one system has. */
const ONLY = { linux: / \/(overlays\/.*|power\/close)$/, windows: / \/(power\/close-games|standby\/desktop|games\/interface)$/ }

/** Text that must not be there, and the invented values that may look like it. */
const PRIVATE = [
  ['home folder', /(?:\/home\/|\/root\b|[A-Z]:[\\/]+Users[\\/]+)[^"'\s]*/gi, /^$/],
  ['network address', /\b(?:\d{1,3}\.){3}\d{1,3}\b/g, /^(192\.0\.2\.\d+|127\.0\.0\.1|0\.0\.0\.0)$/],
  ['hardware address', /\b[0-9a-f]{2}(?:[:-][0-9a-f]{2}){5}\b/gi, /^02[:-]00[:-]00[:-]00[:-]/],
  ['mail address', /[\w.+-]+@[\w-]+\.[a-z]{2,}/gi, /^$/],
  ['key', /\b(?:gh[pousr]_\w{20,}|sk-\w{20,}|AKIA\w{16}|eyJ\w{10,}\.\w+|-----BEGIN [A-Z ]*PRIVATE KEY)/g, /^$/],
  ['name of this account or PC', new RegExp(`\\b(?:${[userInfo().username, hostname()].map(RegExp.escape ?? ((text) => text.replace(/\W/g, '\\$&'))).join('|')})\\b`, 'gi'), /^root$/],
]

const files = (folder) => !existsSync(folder) ? [] : readdirSync(folder, { recursive: true }).map((name) => join(folder, name)).filter((path) => statSync(path).isFile())

export function privateText(text) {
  return PRIVATE.flatMap(([what, pattern, allowed]) => [...text.matchAll(pattern)].filter(([found]) => !allowed.test(found)).map(([found]) => `${what}: ${found}`))
}

function missingRoutes(system) {
  const recorded = new Set(files(join(HERE, 'recordings', system)).map((path) => JSON.parse(readFileSync(path, 'utf8')).route))
  const other = SYSTEMS.find((name) => name !== system)
  return Object.values(JSON.parse(readFileSync(join(HERE, 'routes.json'), 'utf8'))).flat()
    .filter((route) => !recorded.has(route) && !ONLY[other].test(route))
}

function main() {
  // The search must find what it looks for, or its silence means nothing.
  const planted = 'C:\\\\Users\\\\someone 10.1.2.3 aa:bb:cc:dd:ee:ff a@b.org ghp_aaaaaaaaaaaaaaaaaaaaaaaa'
  if (privateText(planted).length !== 5) throw new Error(`the search is broken: ${privateText(planted)}`)

  const faults = SYSTEMS.flatMap((system) => missingRoutes(system).map((route) => `${system}: no recording of ${route}`))
  for (const path of files(HERE)) {
    if (path === fileURLToPath(import.meta.url)) continue
    faults.push(...privateText(readFileSync(path, 'latin1')).map((fault) => `${relative(HERE, path)}: ${fault}`))
  }
  for (const fault of faults) console.error(fault)
  console.log(faults.length ? `${faults.length} faults` : 'every route has its recording, nothing private found')
  process.exitCode = faults.length ? 1 : 0
}

main()
