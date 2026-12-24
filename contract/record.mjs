// Send `requests.json` to a present (Python) server and keep its answers. In a test VM only: see README.md.
//
//   node contract/record.mjs --root <code of the present edition> --python <its python> --work <new folder> [--only <group>]
import { spawn, spawnSync } from 'node:child_process'
import { createHash, randomBytes } from 'node:crypto'
import { chmodSync, copyFileSync, cpSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, symlinkSync, utimesSync, writeFileSync } from 'node:fs'
import { request as httpRequest } from 'node:http'
import { constants, setPriority } from 'node:os'
import { dirname, join, relative, resolve } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'
import { fileURLToPath } from 'node:url'
import { parseArgs } from 'node:util'
import { FILE_DATE, filesUnder, makeSandbox } from './make-sandbox.mjs'
import { marker } from './marks.mjs'

const HERE = dirname(fileURLToPath(import.meta.url))
const WINDOWS = process.platform === 'win32'
const SYSTEM = WINDOWS ? 'windows' : 'linux'
const PORT = 18799 // neither GameCore's own port nor the addons' range
const START_LIMIT_MS = 180000
const SETTLE_MS = 4000 // the first look for pads comes up to 3 s after the start
/** Said again at regular times, whatever is asked: kept only where a request waits for it. */
const PERIODIC_EVENT = 'gp:controllers'
const EVENT_QUIET_MS = 250 // an answer's events come with it or just after
const EVENT_LIMIT_MS = 20000
const LONG_TEXT = 4096
const KEPT_HEADERS = ['content-type', 'cache-control', 'location', 'retry-after', 'x-gc-user', 'set-cookie', 'etag', 'content-range', 'allow']

const sha256 = (bytes) => createHash('sha256').update(bytes).digest('hex')

/** Every file of the player's folders that a request may change: name to bytes. */
function readFiles({ data, home }) {
  const files = new Map()
  for (const [root, prefix] of [[data, ''], [home, '~/']]) {
    if (!existsSync(root)) continue
    for (const item of readdirSync(root, { recursive: true, withFileTypes: true })) {
      if (!item.isFile()) continue
      const path = join(item.parentPath, item.name)
      const name = prefix + relative(root, path).replaceAll('\\', '/')
      // Logs carry the time in their names; the database is compared by what the routes say of it;
      // gamecontrollerdb.txt is made again from the pads' list and gamecontrollerdb_user.txt, with their dates inside.
      if (name.startsWith('logs/') || /\.db(-journal)?$|gamecontrollerdb\.txt$/.test(name)) continue
      try { files.set(name, readFileSync(path)) } catch { /* removed while we were reading */ }
    }
  }
  return files
}

function describeFile(name, bytes) {
  if (name.endsWith('.json')) {
    try { return JSON.parse(bytes.toString('utf8')) } catch { /* a broken file is kept as its sum */ }
  }
  return { sha256: sha256(bytes), bytes: bytes.length }
}

function changedFiles(before, after, group) {
  const changed = {}
  for (const name of [...new Set([...before.keys(), ...after.keys()])].sort()) {
    if (isBackgroundFile(name, group)) continue
    const old = before.get(name), now = after.get(name)
    if (!now) changed[name] = null
    else if (!old || !old.equals(now)) changed[name] = describeFile(name, now)
  }
  return changed
}

function describeBody(bytes, type = '') {
  if (!bytes.length) return null
  if (type.includes('json')) return JSON.parse(bytes.toString('utf8'))
  if (/^text\/|javascript/.test(type) && bytes.length < LONG_TEXT) return bytes.toString('utf8')
  return { sha256: sha256(bytes), bytes: bytes.length }
}

function keptHeaders(headers) {
  const kept = {}
  for (const name of KEPT_HEADERS) {
    if (headers[name] === undefined) continue
    const value = String(headers[name])
    if (name === 'etag') kept[name] = '<ETAG>'
    else if (name === 'set-cookie') kept[name] = value.replace(/=[^;"]{20,};/, '=<COOKIE>;').replace(/expires=[^;]*/i, 'expires=<DATE>')
    else kept[name] = value
  }
  return kept
}

function multipart(upload) {
  const line = 'sandbox-boundary'
  const head = `--${line}\r\nContent-Disposition: form-data; name="${upload.field ?? 'file'}"; filename="${upload.name}"\r\nContent-Type: ${upload.type}\r\n\r\n`
  const bytes = Buffer.concat([Buffer.from(head), readFileSync(join(HERE, 'sandbox/uploads', upload.name)), Buffer.from(`\r\n--${line}--\r\n`)])
  return [bytes, `multipart/form-data; boundary=${line}`]
}

function encodeBody(request) {
  if (request.upload) return multipart(request.upload)
  if (request.text !== undefined) return [Buffer.from(request.text), request.type ?? 'application/json']
  if (request.body !== undefined) return [Buffer.from(JSON.stringify(request.body)), 'application/json']
  return [null, null]
}

function send(request, path) {
  const [bytes, type] = encodeBody(request)
  const headers = { ...(bytes && { 'content-type': type, 'content-length': bytes.length }), ...request.headers }
  return new Promise((done, fail) => {
    const call = httpRequest({ host: '127.0.0.1', port: PORT, method: request.method, path, headers }, (answer) => {
      const parts = []
      answer.on('data', (part) => parts.push(part))
      answer.on('end', () => done({ status: answer.statusCode, headers: answer.headers, bytes: Buffer.concat(parts) }))
    })
    call.on('error', fail)
    call.end(bytes ?? undefined)
  })
}

/** The messages in the frames a server sent, and the code of its close frame if there is one. */
function readFrames(bytes) {
  const messages = []
  let closed
  for (let at = 0; at + 2 <= bytes.length;) {
    const kind = bytes[at] & 0x0f
    let length = bytes[at + 1] & 0x7f, start = at + 2
    if (length === 126) { length = bytes.readUInt16BE(start); start += 2 }
    const content = bytes.subarray(start, start + length)
    if (kind === 1) messages.push(JSON.parse(content.toString('utf8')))
    if (kind === 8) closed = content.length >= 2 ? content.readUInt16BE(0) : 1005
    at = start + length
  }
  return { messages, closed }
}

/**
 * Open a websocket as the request says, keep what comes for a moment, then leave.
 * Not Node's own client: it loses the messages of a server that leaves without a close frame, as the present one does.
 */
function listen(request, path) {
  const headers = { ...request.headers, connection: 'Upgrade', upgrade: 'websocket', 'sec-websocket-version': '13', 'sec-websocket-key': randomBytes(16).toString('base64') }
  return new Promise((done, fail) => {
    const call = httpRequest({ host: '127.0.0.1', port: PORT, path, headers }, (answer) => {
      answer.resume()
      done({ status: answer.statusCode, closed: 1006, messages: [] })
    })
    call.on('error', fail)
    call.on('upgrade', (_answer, socket, head) => {
      const parts = [head]
      let isOurs = false // whether we are the one who leaves
      socket.on('data', (part) => parts.push(part))
      socket.on('error', () => {})
      socket.on('close', () => {
        const { messages, closed } = readFrames(Buffer.concat(parts))
        done({ status: 101, closed: closed ?? (isOurs ? 1000 : 1006), messages })
      })
      sleep(request.wait ?? 1000).then(() => { isOurs = true; socket.destroy() })
    })
    call.end()
  })
}

/** All events of `/ws`, in order, for the whole group. */
async function followEvents() {
  const events = []
  const socket = new WebSocket(`ws://127.0.0.1:${PORT}/ws`)
  socket.addEventListener('message', ({ data }) => events.push(JSON.parse(data)))
  await new Promise((done, fail) => {
    socket.addEventListener('open', done)
    socket.addEventListener('error', () => fail(new Error('/ws refused the recorder')))
  })
  return { events, close: () => socket.close() }
}

async function waitForEvents(events, from, request) {
  await sleep(request.wait ?? EVENT_QUIET_MS)
  if (!request.until) return
  const limit = Date.now() + EVENT_LIMIT_MS
  while (!events.slice(from).some(({ event }) => event === request.until)) {
    if (Date.now() > limit) {
      console.error(`${request.name}: no event ${request.until}`)
      process.exitCode = 1
      return
    }
    await sleep(50)
  }
}

/** The invented commands, under their names; nothing else is on the server's PATH but bash. */
function makeCommands(folder, python) {
  mkdirSync(folder)
  for (const file of readdirSync(join(HERE, 'fake-commands'))) {
    const name = file.replace('.json', '')
    writeFileSync(join(folder, name), `#!/bin/sh\nexec '${python}' -I '${join(HERE, 'python/command.py')}' ${name} "$@"\n`)
    chmodSync(join(folder, name), 0o755)
  }
  symlinkSync('/usr/bin/bash', join(folder, 'bash'))
}

/** The present program with the small stand-ins for what would install, update or fetch. */
function makeCodeRoot(folder, root, sandboxCode) {
  cpSync(root, folder, { recursive: true })
  cpSync(sandboxCode, folder, { recursive: true })
  const standIns = join(HERE, 'python/stand-ins')
  mkdirSync(join(folder, 'install/bin'), { recursive: true })
  mkdirSync(join(folder, 'update'), { recursive: true })
  for (const name of ['gamecore-emu', 'gamecore-addon']) {
    copyFileSync(join(standIns, name), join(folder, 'install/bin', name))
    chmodSync(join(folder, 'install/bin', name), 0o755)
  }
  copyFileSync(join(standIns, 'update.sh'), join(folder, 'update/linux.sh'))
  copyFileSync(join(standIns, 'update.py'), join(folder, 'update/windows.py'))
  // The present server writes the date of some of its own files into the player's.
  for (const file of filesUnder(folder)) utimesSync(file, FILE_DATE, FILE_DATE)
}

function serverEnvironment(work, places, options) {
  const env = {
    GAMECORE_PATH: places.code, GAMECORE_DATA: places.data, GAMECORE_BACKEND_PORT: String(PORT),
    PYTHONUTF8: '1', PYTHONPATH: join(HERE, 'python/no_network'), PYTHONDONTWRITEBYTECODE: '1',
  }
  if (WINDOWS) {
    return { ...env, USERPROFILE: places.home, SystemRoot: process.env.SystemRoot, SystemDrive: process.env.SystemDrive, windir: process.env.windir,
      PATH: `${process.env.SystemRoot}\\System32`, TEMP: work, TMP: work, ProgramData: join(work, 'programdata'), APPDATA: join(places.home, 'AppData'), LOCALAPPDATA: join(places.home, 'AppData') }
  }
  makeCommands(join(work, 'bin'), options.python)
  const runtime = join(work, 'runtime')
  mkdirSync(runtime)
  return { ...env, HOME: places.home, XDG_RUNTIME_DIR: runtime, PATH: join(work, 'bin'), TMPDIR: work, LANG: 'C.UTF-8' }
}

/** Bulk copies of pictures, made at the server's own pace after its start: only the media group asks for them. */
const isBackgroundFile = (name, group) => name.startsWith('emu/covers/') && (group.name !== 'media' || name.endsWith('.miss'))

async function startServer(env, options, log) {
  const server = spawn(options.python, [join(HERE, 'python/serve.py')], { env, cwd: env.GAMECORE_PATH, stdio: ['ignore', 'pipe', 'pipe'] })
  const output = []
  for (const stream of [server.stdout, server.stderr]) stream.on('data', (part) => output.push(part))
  server.on('exit', () => writeFileSync(log, Buffer.concat(output)))
  const limit = Date.now() + START_LIMIT_MS
  for (;;) {
    const answer = await send({ method: 'GET' }, '/api/ready').catch(() => null)
    if (answer?.status === 200) return server
    if (server.exitCode !== null || Date.now() > limit) throw new Error(`the server did not start:\n${Buffer.concat(output)}`)
    await sleep(100)
  }
}

async function stopServer(server) {
  const gone = new Promise((done) => server.once('exit', done))
  if (WINDOWS) spawnSync('taskkill', ['/PID', String(server.pid), '/T', '/F'])
  else server.kill('SIGTERM')
  // A server that waits for a task of its own is ended all the same: its answers are already kept.
  const forced = setTimeout(() => server.kill('SIGKILL'), 8000)
  await gone
  clearTimeout(forced)
}

function prepare(steps, data) {
  for (const step of steps) {
    if (step.remove) rmSync(join(data, step.remove), { recursive: true })
    else if (step.copy) copyFileSync(join(HERE, 'sandbox', step.copy), join(data, step.to))
    else {
      mkdirSync(dirname(join(data, step.write)), { recursive: true })
      writeFileSync(join(data, step.write), step.text)
    }
  }
}

/** Put the saved values where the request names them: `{DATA}`, `{newProfile}`. */
function fill(value, saved) {
  if (typeof value === 'string') return Object.entries(saved).reduce((text, [name, real]) => text.replaceAll(`{${name}}`, real), value)
  if (Array.isArray(value)) return value.map((item) => fill(item, saved))
  if (value && typeof value === 'object') return Object.fromEntries(Object.entries(value).map(([key, item]) => [key, fill(item, saved)]))
  return value
}

/** Routes served without the `/api` in front. */
const isPage = (template) => /^\/(login|cover|overlay|gc\/|ws|assets\/)/.test(template) && !template.startsWith('/overlays')

function valueToSave(from, answer, body) {
  return from === 'cookie' ? String(answer.headers['set-cookie']).split(';')[0] : String(body[from])
}

/** Send one request and describe everything it did. */
async function recordRequest(request, group, state) {
  const [routeMethod, template] = request.route.split(' ')
  const path = request.path ?? (isPage(template) ? template : `/api${template}`)
  const method = request.method ?? routeMethod
  const real = { ...fill(request, state.saved), method }
  const firstEvent = state.events.length
  const answer = method === 'WEBSOCKET' ? await listen(real, path) : await send(real, fill(path, state.saved))
  await waitForEvents(state.events, firstEvent, request)
  const body = method === 'WEBSOCKET'
    ? { closed: answer.closed, messages: answer.messages }
    : describeBody(answer.bytes, answer.headers['content-type'])
  for (const [name, from] of Object.entries(request.save ?? {})) state.saved[name] = valueToSave(from, answer, body)
  const files = readFiles(state.places)
  const mark = marker([...state.marks, ...Object.entries(state.saved).filter(([name]) => name !== 'DATA').map(([name, value]) => [value, `<${name}>`])])
  const { name, route, compare, save, headers = {}, upload } = request
  const recording = {
    group: group.name, name, route, ...(compare && { compare }), ...(save && { save }), ...(group.prepare && { prepare: group.prepare }), ...(group.pads && { pads: group.pads }),
    request: { method, path, headers, body: request.body ?? request.text ?? null, ...(upload && { upload }) },
    status: answer.status, headers: mark(keptHeaders(answer.headers ?? {})), body: mark(body),
    events: mark(state.events.slice(firstEvent).filter(({ event }) => event !== PERIODIC_EVENT || event === request.until)), files: mark(changedFiles(state.files, files, group)),
  }
  state.files = files
  return recording
}

async function recordGroup(group, number, options) {
  const work = join(options.work, group.name)
  const quote = WINDOWS ? '"' : "'"
  const game = { path: options.python, args: quote + join(HERE, 'python/fake_game.py') + quote }
  const sandbox = makeSandbox(work, { game })
  const places = { ...sandbox, code: join(work, 'root') }
  makeCodeRoot(places.code, options.root, sandbox.code)
  prepare(group.prepare ?? [], places.data)
  const beforeStart = readFiles(places)
  const server = await startServer({ ...serverEnvironment(work, places, options), ...(group.pads && { GAMECORE_SANDBOX_PADS: JSON.stringify(group.pads) }) }, options, join(options.work, `${group.name}.log`))
  const feed = await followEvents()
  await sleep(SETTLE_MS)
  // The BIOS folder is looked at once, some seconds after the start: let it pass before the first request.
  if (!group.noBiosLook) await waitForEvents(feed.events, 0, { name: `${group.name}: start`, until: 'bios:filed' })
  const state = {
    places, events: feed.events, saved: { DATA: places.data }, files: group.filesFromStart ? beforeStart : readFiles(places),
    marks: [[places.data, '<DATA>'], [places.home, '<HOME>'], [places.code, '<CODE>'], [work, '<WORK>'],
      [game.args, '<GAME_ARGS>'], [options.python, '<GAME>'], [HERE, '<CONTRACT>'], [`:${PORT}`, ':<PORT>']],
  }
  try {
    for (const [index, request] of group.requests.entries()) {
      if (request.only && request.only !== SYSTEM) continue
      const recording = await recordRequest(request, group, state)
      const file = `${String(number).padStart(2, '0')}${String(index + 1).padStart(2, '0')}-${request.name}.json`
      writeFileSync(join(options.out, file), `${JSON.stringify(recording, null, 2)}\n`)
      console.log(`${file}  ${recording.status}`)
    }
  } finally {
    feed.close()
    await stopServer(server)
  }
}

async function main() {
  // A scheduled task starts below normal, and a VM that draws an interface leaves such a server nothing.
  if (WINDOWS) setPriority(constants.priority.PRIORITY_NORMAL)
  const { values } = parseArgs({ options: { root: { type: 'string' }, python: { type: 'string' }, work: { type: 'string' }, only: { type: 'string' } } })
  if (!values.root || !values.python || !values.work) throw new Error('--root, --python and --work are needed: see the top of this file')
  const options = { root: resolve(values.root), python: resolve(values.python), work: resolve(values.work), out: join(HERE, 'recordings', SYSTEM) }
  mkdirSync(options.work, { recursive: true })
  if (!values.only) rmSync(options.out, { recursive: true, force: true })
  mkdirSync(options.out, { recursive: true })
  const { groups } = JSON.parse(readFileSync(join(HERE, 'requests.json'), 'utf8'))
  for (const [index, group] of groups.entries()) {
    if (group.only && group.only !== SYSTEM) continue
    if (!values.only || values.only === group.name) await recordGroup(group, index + 1, options)
  }
}

await main()
