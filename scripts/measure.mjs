// Measure one edition of GameCore, the present or the new one, with the same steps. docs/measures/README.md says how.
//
//   node scripts/measure.mjs server --work <new folder> --code <its code> --command "<starts the server>"
//   node scripts/measure.mjs rest --names python,electron      an installed console that is running, at rest
//   node scripts/measure.mjs time --command "<build, test or install>" [--before "<undo it>"]
//   node scripts/measure.mjs size <file or folder>...
//   node scripts/measure.mjs pictures --work <new folder> --command "<sign in>" --shot "<writes a picture to {file}>" [--seconds 60]
//                              each file is named after the milliseconds since the command: the first that shows the home is the answer
//
// In a command, {port}, {data} and {code} are filled in. All: --edition <name>, --out <file.json>, --runs <n>.
// `--try` takes few and short samples: it proves that a command line works and marks its result as no measure.
import { execFileSync, spawn, spawnSync } from 'node:child_process'
import { closeSync, lstatSync, openSync, readdirSync, readFileSync, writeFileSync, existsSync, mkdirSync } from 'node:fs'
import { Agent, request as httpRequest } from 'node:http'
import { cpus, release, totalmem } from 'node:os'
import { join, resolve } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'
import { parseArgs } from 'node:util'
import { makeSandbox } from '../contract/make-sandbox.mjs'

const WINDOWS = process.platform === 'win32'
const PORT = 18798
const LEAST_RUNS = 5
const START_LIMIT_MS = 120000
const ROUTES = ['/ready', '/systems', '/systems/nes/games', '/playtime', '/profiles', '/themes', '/covers/nes/Meadow%20Quest%20(USA).nes']

const { values: options, positionals: [subject, ...rest] } = parseArgs({
  allowPositionals: true,
  options: {
    edition: { type: 'string', default: 'unnamed' }, out: { type: 'string' }, runs: { type: 'string', default: String(LEAST_RUNS) }, try: { type: 'boolean' },
    work: { type: 'string' }, code: { type: 'string' }, command: { type: 'string' }, before: { type: 'string' }, names: { type: 'string' },
    shot: { type: 'string' }, seconds: { type: 'string', default: '60' },
  },
})
const SAMPLE = options.try
  ? { runs: 2, requests: 20, settle_s: 5, rest_s: 5 }
  : { runs: Number(options.runs), requests: 300, settle_s: 60, rest_s: 60 }

const round = (value) => Number(value.toPrecision(4))

/** The value at a share of the sorted list, nearest rank. */
export function percentile(values, share) {
  const sorted = [...values].sort((a, b) => a - b)
  return sorted[Math.max(0, Math.ceil(share * sorted.length) - 1)]
}

const spread = (unit, values) => ({ unit, median: round(percentile(values, 0.5)), min: round(Math.min(...values)), max: round(Math.max(...values)), runs: values.map(round) })

// ── processes ────────────────────────────────────────────────────────────────

const LIST_ON_WINDOWS = `
$memory = @{}; Get-CimInstance Win32_PerfRawData_PerfProc_Process | ForEach-Object { $memory[[string]$_.IDProcess] = $_.WorkingSetPrivate }
Get-CimInstance Win32_Process | ForEach-Object { [pscustomobject]@{ pid = $_.ProcessId; parent = $_.ParentProcessId; line = "$($_.Name) $($_.CommandLine)";
  cpu_s = ($_.KernelModeTime + $_.UserModeTime) / 1e7; bytes = [int64]$memory[[string]$_.ProcessId] } } | ConvertTo-Json -Compress`

const TICKS_PER_S = WINDOWS ? 0 : Number(execFileSync('getconf', ['CLK_TCK'], { encoding: 'utf8' }))

function readLinuxProcess(pid) {
  try {
    // After the name, which may hold spaces and brackets.
    const fields = readFileSync(`/proc/${pid}/stat`, 'utf8').replace(/^.*\) /s, '').split(' ')
    const line = readFileSync(`/proc/${pid}/cmdline`, 'utf8').replaceAll('\0', ' ')
    let bytes = 0
    try { bytes = Number(/^Pss:\s+(\d+)/m.exec(readFileSync(`/proc/${pid}/smaps_rollup`, 'utf8'))[1]) * 1024 } catch { /* another account's */ }
    return [{ pid, parent: Number(fields[1]), line, cpu_s: (Number(fields[11]) + Number(fields[12])) / TICKS_PER_S, bytes }]
  } catch { return [] } // ended meanwhile
}

function processes() {
  if (!WINDOWS) return readdirSync('/proc').filter((name) => /^\d+$/.test(name)).flatMap((pid) => readLinuxProcess(Number(pid)))
  return JSON.parse(execFileSync('powershell', ['-NoProfile', '-Command', LIST_ON_WINDOWS], { encoding: 'utf8', maxBuffer: 1 << 26 }))
}

/** The processes that match and all they started. */
function family(all, isRoot) {
  const found = new Set(all.filter(isRoot).map(({ pid }) => pid))
  for (let before = -1; before !== found.size;) {
    before = found.size
    for (const { pid, parent } of all) if (found.has(parent)) found.add(pid)
  }
  return all.filter(({ pid }) => found.has(pid) && pid !== process.pid)
}

/** Memory now and processor over some time: `% of one core`. */
async function atRest(isRoot) {
  const first = family(processes(), isRoot)
  const start = performance.now()
  await sleep(SAMPLE.rest_s * 1000)
  const last = family(processes(), isRoot)
  const seconds = (performance.now() - start) / 1000
  if (!last.length) throw new Error('no such process')
  const before = new Map(first.map(({ pid, cpu_s }) => [pid, cpu_s]))
  const used = last.reduce((sum, { pid, cpu_s }) => sum + cpu_s - (before.get(pid) ?? 0), 0)
  return { memory_mib: last.reduce((sum, { bytes }) => sum + bytes, 0) / 2 ** 20, cpu_percent: (used / seconds) * 100, processes: last.length }
}

// ── the server alone ─────────────────────────────────────────────────────────

const agent = new Agent({ keepAlive: true, maxSockets: 1 })

function send(path, method = 'GET', body = null) {
  const bytes = body && JSON.stringify(body)
  return new Promise((done, fail) => {
    const start = performance.now()
    const call = httpRequest({ agent, host: '127.0.0.1', port: PORT, method, path: `/api${path}`, headers: bytes ? { 'content-type': 'application/json', 'content-length': Buffer.byteLength(bytes) } : {} }, (answer) => {
      answer.resume()
      answer.on('end', () => done({ status: answer.statusCode, ms: performance.now() - start }))
    })
    call.on('error', fail)
    call.end(bytes ?? undefined)
  })
}

async function startServer(places) {
  const log = openSync(resolve(options.work, 'server.log'), 'a')
  const fill = (text) => text.replaceAll('{port}', PORT).replaceAll('{data}', places.data).replaceAll('{code}', places.code)
  const start = performance.now()
  const server = spawn(fill(options.command), {
    shell: true, detached: !WINDOWS, cwd: places.code, stdio: ['ignore', 'ignore', log],
    env: { ...process.env, GAMECORE_PATH: places.code, GAMECORE_DATA: places.data, GAMECORE_BACKEND_PORT: String(PORT), HOME: places.home, USERPROFILE: places.home },
  })
  closeSync(log)
  while ((await send('/ready').catch(() => null))?.status !== 200) {
    if (server.exitCode !== null) throw new Error(`the server left with code ${server.exitCode}: see server.log in ${options.work}`)
    if (performance.now() - start > START_LIMIT_MS) throw new Error('the server is not ready')
    await sleep(5)
  }
  return { server, ms: performance.now() - start }
}

async function stopServer(server) {
  if (server.exitCode !== null) return
  const gone = new Promise((done) => server.once('exit', done))
  if (WINDOWS) spawnSync('taskkill', ['/PID', String(server.pid), '/T', '/F'])
  else process.kill(-server.pid, 'SIGTERM')
  const forced = setTimeout(() => { if (!WINDOWS) process.kill(-server.pid, 'SIGKILL') }, 10000)
  await gone
  clearTimeout(forced)
  while (await send('/ready').then(() => true, () => false)) await sleep(100)
}

/** From the request to the event that says the game runs. */
async function launchTime(places) {
  const socket = new WebSocket(`ws://127.0.0.1:${PORT}/ws`)
  await new Promise((done, fail) => { socket.onopen = done; socket.onerror = () => fail(new Error('/ws refused')) })
  const heard = (wanted) => new Promise((done) => socket.addEventListener('message', ({ data }) => { if (JSON.parse(data).event === wanted) done() }))
  const started = heard('game:started'), finished = heard('game:finished')
  const start = performance.now()
  const game = 'Comet Run (USA).cue'
  const { status } = await send('/games/launch', 'POST', { system_id: 'olddisc', rom_path: join(places.data, 'emu/olddisc', game), game_key: game })
  if (status !== 200) throw new Error(`the game was refused: ${status}`)
  await started
  const ms = performance.now() - start
  await sleep(1000)
  await send('/games/kill', 'POST')
  await finished
  socket.close()
  return ms
}

async function measureServer() {
  if (!options.work || !options.code || !options.command) throw new Error('--work, --code and --command are needed')
  mkdirSync(options.work, { recursive: true })
  const gameFile = resolve(options.work, 'game.mjs')
  writeFileSync(gameFile, 'setTimeout(() => {}, 600000)\n')
  const quote = WINDOWS ? '"' : "'"
  const samples = {}
  const add = (name, unit, value) => ((samples[name] ??= { unit, values: [] }).values.push(value))
  for (const library of ['small', 'large']) {
    const places = { ...makeSandbox(resolve(options.work, library), { large: library === 'large', game: { path: process.execPath, args: quote + gameFile + quote } }), code: resolve(options.code) }
    for (let run = 0; run < SAMPLE.runs; run++) {
      const { server, ms } = await startServer(places)
      try {
        add(`${library}: start to ready`, 'ms', ms)
        add(`${library}: first list of games, folder read`, 'ms', (await send('/systems/nes/games')).ms)
        for (const route of ROUTES) {
          const times = []
          for (let i = 0; i < SAMPLE.requests; i++) {
            const answer = await send(route)
            if (answer.status !== 200) throw new Error(`${route}: ${answer.status}`)
            times.push(answer.ms)
          }
          add(`${library}: ${route} median`, 'ms', percentile(times, 0.5))
          add(`${library}: ${route} p95`, 'ms', percentile(times, 0.95))
        }
        await sleep(SAMPLE.settle_s * 1000)
        const { memory_mib, cpu_percent } = await atRest(({ pid }) => pid === server.pid)
        add(`${library}: memory at rest`, 'MiB', memory_mib)
        add(`${library}: processor at rest`, '% of one core', cpu_percent)
        if (library === 'small') add('launch to game started', 'ms', await launchTime(places))
      } finally {
        await stopServer(server)
      }
    }
  }
  return Object.fromEntries(Object.entries(samples).map(([name, { unit, values }]) => [name, spread(unit, values)]))
}

// ── the rest ─────────────────────────────────────────────────────────────────

/** The console as it runs, installed. One family per name, and all of them together. */
async function measureRest() {
  if (!options.names) throw new Error('--names is needed')
  const names = options.names.split(',')
  const rows = {}
  for (const [label, wanted] of [...names.map((name) => [name, [name]]), ['together', names]]) {
    const runs = []
    for (let run = 0; run < SAMPLE.runs; run++) runs.push(await atRest(({ line, pid }) => pid !== process.pid && wanted.some((name) => line.split(' ')[0].includes(name))))
    rows[`${label}: memory at rest`] = spread('MiB', runs.map(({ memory_mib }) => memory_mib))
    rows[`${label}: processor at rest`] = spread('% of one core', runs.map(({ cpu_percent }) => cpu_percent))
  }
  return rows
}

function runCommand(command) {
  const start = performance.now()
  const { status } = spawnSync(command, { shell: true, stdio: ['ignore', 'ignore', 'inherit'] })
  if (status !== 0) throw new Error(`${command}: code ${status}`)
  return (performance.now() - start) / 1000
}

function measureTime() {
  if (!options.command) throw new Error('--command is needed')
  const runs = Array.from({ length: SAMPLE.runs }, () => {
    if (options.before) runCommand(options.before)
    return runCommand(options.command)
  })
  return { [options.command]: spread('s', runs) }
}

/** For what only the eye can tell. From outside the VM, so that it costs the VM little. */
async function takePictures() {
  if (!options.work || !options.command || !options.shot) throw new Error('--work, --command and --shot are needed')
  const rows = {}
  for (let run = 1; run <= SAMPLE.runs; run++) {
    const folder = resolve(options.work, String(run))
    mkdirSync(folder, { recursive: true })
    runCommand(options.command)
    const start = performance.now()
    for (let at = 0; at < Number(options.seconds) * 1000; at = performance.now() - start) {
      runCommand(options.shot.replaceAll('{file}', join(folder, `${String(Math.round(at)).padStart(6, '0')}.png`)))
      await sleep(250)
    }
    rows[`run ${run}`] = { unit: 'pictures', median: readdirSync(folder).length }
  }
  return rows
}

function bytesOf(path) {
  const found = lstatSync(path)
  if (!found.isDirectory()) return found.size
  return readdirSync(path).reduce((sum, name) => sum + bytesOf(join(path, name)), 0)
}

const measureSize = () => Object.fromEntries(rest.map((path) => [path, { unit: 'MiB', median: round(bytesOf(path) / 2 ** 20) }]))

async function main() {
  const measures = { server: measureServer, rest: measureRest, time: measureTime, pictures: takePictures, size: measureSize }
  if (!measures[subject]) throw new Error(`what to measure: ${Object.keys(measures).join(', ')}`)
  if (!options.try && !(SAMPLE.runs >= LEAST_RUNS)) throw new Error(`at least ${LEAST_RUNS} runs`)
  if (options.out && existsSync(options.out)) throw new Error(`${options.out} exists: a measure is never written over`)
  const rows = await measures[subject]()
  const result = {
    ...(options.try && { warning: 'a try, not a measure' }), edition: options.edition, subject, date: new Date().toISOString().slice(0, 10),
    machine: { system: `${process.platform} ${release()}`, processor: cpus()[0].model, threads: cpus().length, memory_mib: Math.round(totalmem() / 2 ** 20) },
    sample: SAMPLE, rows,
  }
  if (options.out) writeFileSync(options.out, `${JSON.stringify(result, null, 2)}\n`)
  if (options.try) console.log('a try, not a measure')
  console.table(Object.fromEntries(Object.entries(rows).map(([name, { runs, ...row }]) => [name, row])))
}

await main()
