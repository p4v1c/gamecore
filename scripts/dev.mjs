// `npm run dev`: the server on a fake PC with invented data, and the interface, both renewed when a file changes.
//
//   --as linux|windows   what the fake PC says it is (this system by default)
//   --shell              the windows of GameCore too, instead of a browser
//   --real               this very PC, with the invented data; asks first
//
// The data is in `.sandbox/`: delete the folder to start afresh.
import { spawn, spawnSync } from 'node:child_process'
import { copyFileSync, cpSync, existsSync, mkdirSync, readdirSync, statSync } from 'node:fs'
import { createRequire } from 'node:module'
import { dirname, join } from 'node:path'
import { createInterface } from 'node:readline/promises'
import { setTimeout as sleep } from 'node:timers/promises'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { parseArgs } from 'node:util'

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..')
const SANDBOX = join(ROOT, '.sandbox')
const IS_WINDOWS = process.platform === 'win32'
const PROGRAM = IS_WINDOWS ? 'gamecore.exe' : 'gamecore'
// Neither 8765, where an installed GameCore answers, nor 8770 to 8799, the addons' own.
const SERVER_PORT = 18765
const PAGE_PORT = 5173
const SERVER = `http://127.0.0.1:${SERVER_PORT}`
const PAGE = `http://127.0.0.1:${PAGE_PORT}`
const LOOK_EVERY_MS = 700
const START_LIMIT_MS = 15000
/** What the server does not see of the desktop of the person who works. */
const DESKTOP_VARIABLES = ['DISPLAY', 'WAYLAND_DISPLAY', 'DBUS_SESSION_BUS_ADDRESS', 'XDG_RUNTIME_DIR', 'NOTIFY_SOCKET']

function stop(sentence) {
  console.error(`\n${sentence}\n`)
  process.exit(1)
}

function checkTools() {
  const answers = (command) => spawnSync(command, ['--version'], { stdio: 'ignore' }).status === 0
  const missing = []
  if (Number(process.versions.node.split('.')[0]) < 22) missing.push('Node 22 or later: https://nodejs.org')
  if (!answers('cargo')) missing.push('Rust: https://rustup.rs')
  // On Windows the compiler of C is not on the PATH: cargo finds it, or says how to install it.
  if (!IS_WINDOWS && !answers('cc')) missing.push('a C compiler: sudo pacman -S base-devel')
  if (!existsSync(join(ROOT, 'frontend/node_modules'))) missing.push('the libraries of the interface: npm install')
  if (missing.length) stop(`Missing:\n${missing.map((line) => `  - ${line}`).join('\n')}`)
}

async function agreeToRealPc() {
  if (!process.stdin.isTTY) stop('--real asks a question: start it in a terminal.')
  const terminal = createInterface({ input: process.stdin, output: process.stdout })
  const answer = await terminal.question('The sound, the network, the screen and the power of THIS PC will obey. Type yes to go on: ')
  terminal.close()
  if (answer.trim() !== 'yes') process.exit(0)
}

/** Invented games and settings, made once. The themes are those of the checkout, each time. */
async function makeSandbox(system) {
  const maker = join(ROOT, 'contract/make-sandbox.mjs')
  if (!existsSync(join(SANDBOX, 'data')) && existsSync(maker)) {
    const game = { path: join(SANDBOX, PROGRAM), args: 'fake-game' }
    const { makeSandbox } = await import(pathToFileURL(maker))
    makeSandbox(join(SANDBOX, 'new'), { system, game })
    for (const name of ['data', 'home']) cpSync(join(SANDBOX, 'new', name), join(SANDBOX, name), { recursive: true })
  }
  for (const name of ['data', 'home']) mkdirSync(join(SANDBOX, name), { recursive: true })
  copyThemes()
}

function copyThemes() {
  cpSync(join(ROOT, 'themes'), join(SANDBOX, 'data/config/themes'), { recursive: true })
}

function build() {
  return new Promise((done) => {
    const cargo = spawn('cargo', ['build', '-p', 'backend', '--features', 'fake'], { cwd: ROOT, stdio: 'inherit' })
    cargo.on('exit', (code) => done(code === 0))
  })
}

function serverEnvironment({ system, isReal }) {
  const environment = {
    ...process.env,
    GAMECORE_PATH: ROOT,
    GAMECORE_DATA: join(SANDBOX, 'data'),
    GAMECORE_BACKEND_PORT: String(SERVER_PORT),
    GAMECORE_FAKE: isReal ? '' : system,
    // Some files go to the account's own folder: never the real one.
    HOME: join(SANDBOX, 'home'),
    USERPROFILE: join(SANDBOX, 'home'),
  }
  if (!isReal) for (const name of DESKTOP_VARIABLES) delete environment[name]
  return environment
}

class Server {
  #process = null
  #options

  constructor(options) {
    this.#options = options
    // Whatever ends us ends it.
    process.on('exit', () => this.#process?.kill())
  }

  async start() {
    await this.stop()
    // A copy: Windows does not let cargo replace a program that runs.
    copyFileSync(join(ROOT, 'target/debug', PROGRAM), join(SANDBOX, PROGRAM))
    const child = spawn(join(SANDBOX, PROGRAM), ['serve'], { env: serverEnvironment(this.#options), stdio: 'inherit' })
    this.#process = child
    child.on('exit', (code) => {
      if (this.#process === child) console.error(`[dev] the server ended (${code}); it starts again at the next change`)
    })
    const limit = Date.now() + START_LIMIT_MS
    while (Date.now() < limit && child.exitCode === null) {
      if (await fetch(`${SERVER}/api/ready`).then((answer) => answer.ok, () => false)) return
      await sleep(100)
    }
  }

  async stop() {
    const child = this.#process
    this.#process = null
    if (!child || child.exitCode !== null) return
    const gone = new Promise((done) => child.once('exit', done))
    child.kill()
    await gone
  }
}

/** The number of files of a folder and the date of the newest: it changes with any of them. */
function stateOf(folder) {
  const dates = readdirSync(join(ROOT, folder), { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile())
    // A file an editor replaces is gone for an instant.
    .map((entry) => statSync(join(entry.parentPath, entry.name), { throwIfNoEntry: false })?.mtimeMs ?? 0)
  return `${dates.length} ${Math.max(0, ...dates)}`
}

/** By looking, not by asking the system: a desktop's file indexer often leaves none of the watches Linux allows. */
async function follow(folders, act) {
  const read = () => folders.map(stateOf).join()
  for (let known = read(); ; await sleep(LOOK_EVERY_MS)) {
    const now = read()
    if (now === known) continue
    known = now
    await act()
  }
}

/** The interface stays behind its first picture until it knows the grid: it gets an empty one. */
// ponytail: only while `packs` is not written; delete it with the last "not ready yet" of the grid.
const emptyGrid = {
  name: 'empty-grid',
  configureServer({ middlewares }) {
    middlewares.use(async (request, response, next) => {
      if (!['/api/systems', '/api/apps'].includes(request.url)) return next()
      const status = await fetch(SERVER + request.url).then((answer) => answer.status, () => 0)
      if (status !== 503) return next()
      response.setHeader('content-type', 'application/json').end('[]')
    })
  },
}

async function startPage() {
  // Said at each start about the way the interface is set up, and nothing here can change it.
  process.env.VITE_CJS_IGNORE_WARNING = 'true'
  const require = createRequire(join(ROOT, 'frontend/package.json'))
  const { createServer } = await import(pathToFileURL(join(dirname(require.resolve('vite/package.json')), 'dist/node/index.js')))
  // The guard of the server takes its own address only: that is what it is told, for the websocket too.
  const target = { target: SERVER, changeOrigin: true, ws: true, headers: { origin: SERVER } }
  const paths = ['/api', '/ws', '/covers', '/assets', '/themes', '/gc', '/login']
  const page = await createServer({
    root: join(ROOT, 'frontend'),
    configFile: join(ROOT, 'frontend/vite.config.ts'),
    plugins: [emptyGrid],
    server: {
      // Without it only the name `localhost` answers on some PCs.
      host: '127.0.0.1',
      port: PAGE_PORT,
      strictPort: true,
      open: false,
      watch: { usePolling: true, interval: LOOK_EVERY_MS },
      proxy: Object.fromEntries(paths.map((path) => [path, target])),
    },
  })
  await page.listen()
}

function startShell() {
  const folder = join(ROOT, 'electron')
  if (!existsSync(join(folder, 'package.json'))) stop('--shell: the folder electron/ is not here yet.')
  const electron = createRequire(join(folder, 'package.json'))('electron')
  return spawn(electron, [folder], { env: { ...process.env, GAMECORE_URL: PAGE }, stdio: 'inherit' })
}

async function main() {
  const { values } = parseArgs({ options: { as: { type: 'string' }, shell: { type: 'boolean' }, real: { type: 'boolean' } } })
  const system = values.as ?? (IS_WINDOWS ? 'windows' : 'linux')
  if (!['linux', 'windows'].includes(system)) stop('--as is linux or windows')
  checkTools()
  if (values.real) await agreeToRealPc()
  await makeSandbox(system)
  if (!await build()) process.exit(1)

  const server = new Server({ system, isReal: values.real })
  let shell = null
  let isStopping = false
  const end = async () => {
    // Asked twice: at once. The server was told the first time.
    if (isStopping) process.exit(1)
    isStopping = true
    shell?.kill()
    // The page is not closed: Ctrl-C also ends the helper of Vite, whose close then never comes back.
    await server.stop()
    process.exit()
  }
  for (const signal of ['SIGINT', 'SIGTERM']) process.on(signal, end)

  await server.start()
  // The old server runs until the new one is built.
  follow(['backend/src', 'platform/src'], async () => { if (await build()) await server.start() })
  // The page is to be loaded again by hand: the interface keeps the theme it started with.
  follow(['themes'], copyThemes)
  await startPage()
  if (values.shell) shell = startShell()
  console.log(`\n  GameCore on a ${values.real ? 'REAL' : `fake ${system}`} PC: ${PAGE}\n`)
}

await main()
