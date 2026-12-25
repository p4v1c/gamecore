// A GameCore server that answers invented data, for the pictures (take.mjs). No dependency, loopback only.
import { createHash } from 'node:crypto'
import { existsSync, readFileSync, readdirSync } from 'node:fs'
import { createServer } from 'node:http'
import { extname, join } from 'node:path'

const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.json': 'application/json', '.svg': 'image/svg+xml', '.png': 'image/png', '.webp': 'image/webp', '.woff2': 'font/woff2' }

const CONSOLES = [
  ['nes', 'Nintendo Entertainment System', 'NES', '#d32f2f', 14], ['snes9x', 'Super Nintendo', 'SNES', '#7b5ea7', 23],
  ['gopher64', 'Nintendo 64', 'N64', '#2e7d32', 9], ['dolphin', 'GameCube', 'GC', '#6a5acd', 12],
  ['megadrive', 'Mega Drive', 'MD', '#1565c0', 7], ['dreamcast', 'Dreamcast', 'DC', '#f57c00', 5],
  ['duckstation', 'PlayStation', 'PS1', '#9e9e9e', 18], ['pcsx2', 'PlayStation 2', 'PS2', '#0d47a1', 31],
  ['ppsspp', 'PlayStation Portable', 'PSP', '#1e64ff', 4], ['gba', 'Game Boy Advance', 'GBA', '#5e35b1', 0],
]
const APPS = [['youtube', 'YouTube', '#ff0000'], ['twitch', 'Twitch', '#9146ff'], ['steam', 'Steam', '#1b2838']]
const FIRST = ['Meadow', 'Pixel', 'Comet', 'Velvet', 'Iron', 'Silent', 'Copper', 'Lunar']
const SECOND = ['Quest', 'Harbour', 'Run', 'Kingdom', 'Garden', 'Racer', 'Tactics']

const systems = [
  ...APPS.slice(0, 2).map(([id, label, color]) => ({ id, kind: 'app', type: 'application', label, platform: 'Web', color, iconPath: `assets/logos/${id}.png`, path: '', args: '', art: {} })),
  ...CONSOLES.map(([id, label, platform, color, gameCount]) => ({
    id, kind: 'emulator', type: 'emulator', label, platform, color, iconPath: `assets/logos/${id}.png`, romsPath: `emu/${id}/`, extensions: ['*.rom', '*.zip'], path: '', args: '', gameCount,
    art: { console: `/api/systems/${id}/art/console` },
  })),
]

function gamesOf(id, count) {
  return Array.from({ length: count }, (_, at) => {
    const name = `${FIRST[at % 8]} ${SECOND[(at * 3) % 7]}${at > 6 ? ` ${at}` : ''}`
    return { filename: `${name} (USA).rom`, display_name: name, path: `/games/${id}/${name} (USA).rom`, size: 1048576 * (at + 1), ext: 'ROM' }
  }).sort((a, b) => a.display_name.localeCompare(b.display_name))
}

const lists = new Map(systems.map((system) => [system.id, gamesOf(system.id, system.gameCount ?? 0)]))
const playtime = [...lists].flatMap(([id, games]) => games.slice(0, 3).map((game, at) => ({
  game_key: game.filename, system_id: id, total_secs: 4000 * (at + 1) + id.length * 700, session_count: at + 2, last_played: `2026-0${at + 1}-1${at}T2${at}:15:00`,
})))

const PALETTE = [['#b8501b', 'Ember'], ['#127a6d', 'Teal'], ['#2563a8', 'Blue'], ['#3f7d20', 'Green'], ['#b3261e', 'Red'], ['#4b5563', 'Slate'], ['#a3245c', 'Rose'], ['#8a6a00', 'Ochre']].map(([color, name]) => ({ color, name }))
const PAD = { id: '02:00:00:00:00:01', player: 1, name: 'DualSense Wireless Controller', kernelName: 'DualSense Wireless Controller', vendor: '054c', product: '0ce6', connection: 'Bluetooth', battery: 70, charging: false, known: 'table', controls: null, analogTriggers: true }
const NETWORKS = [['Invented Home', 82, 'WPA2', 36, '5 GHz', '540 Mb/s'], ['Cafe: Free', 47, 'Open', 1, '2.4 GHz', '65 Mb/s'], ['Neighbour', 23, 'WPA3', 1, '6 GHz', '1200 Mb/s']]

const catalog = [...CONSOLES.map(([id, label, platform, color], at) => ({ id, kind: 'emulator', label, platform, color, family: at < 4 || id === 'gba' ? 'Nintendo' : id.startsWith('p') || id === 'duckstation' ? 'Sony' : 'Sega', emulatorName: `${label} Emulator`, installed: at !== 5, present: at !== 5 })),
  ...APPS.map(([id, label, color], at) => ({ id, kind: 'app', label, platform: 'Web', color, family: '', emulatorName: label, installed: at !== 2, present: null }))]
  .map((entry) => ({ ...entry, logo: `assets/logos/${entry.id}.png`, description: 'An invented description', origin: 'shipped', version: '1.2.3', restricted: [] }))

const bios = ['duckstation', 'pcsx2'].map((id, at) => ({ id, label: CONSOLES.find((c) => c[0] === id)[1], platform: 'PS', color: '#336699', dir: `/data/bios/${id}`, status: at ? 'absent' : 'ok', installed: true,
  files: [{ file: 'boot.bin', path: `/data/bios/${id}/boot.bin`, required: true, note: 'Boot ROM of the console.', status: at ? 'absent' : 'ok', verified: !at, expected_md5: '9a0364b9e99bb480dd25e1f0284c8555' },
    { file: 'other.bin', path: `/data/bios/${id}/other.bin`, required: false, note: 'Another region.', status: 'mismatch', verified: true, expected_md5: '00', actual_md5: 'ac' }] }))

const MAPPING_FIELDS = [['a', 'button', 'the bottom face button'], ['b', 'button', 'the right face button'], ['x', 'button', 'the left face button'], ['y', 'button', 'the top face button'], ['leftx', 'axis', 'the left stick, to the right']]

/** What a test or a picture changes between two loads. */
export const box = { theme: null, themes: '', dist: '', catalog: '', platform: 'windows', profiles: 1, portal: false, session: {}, isBezel: false, requests: [] }

function themeIndex() {
  const themes = readdirSync(box.themes).filter((id) => !id.startsWith('_') && existsSync(join(box.themes, id, 'theme.json')))
    .map((id) => ({ entry: 'index.js', styles: 'theme.css', preview: 'preview.png', home: null, launch: null, sounds: null, settings: null, ...JSON.parse(readFileSync(join(box.themes, id, 'theme.json'), 'utf8')), compatible: true, warnings: [] }))
  return { sdk_version: 12, active: box.theme, themes }
}

const profiles = () => ({ active: 'a1', auto_login: false, palette: PALETTE, separate_saves: ['Super Nintendo', 'PlayStation'], shared_saves: ['GameCube'],
  profiles: [{ id: 'a1', name: 'Maple', color: '#127a6d', avatar: 'fox', created: '2025-01-02T03:04:05+00:00', primary: true, controllers: [] },
    { id: 'b2', name: 'Comet', color: '#2563a8', avatar: null, created: '2025-02-03T04:05:06+00:00', primary: false, theme: 'shelf', controllers: [] }].slice(0, box.profiles) })

const bezel = { system_id: 'nes', source: 'system', asset: '/assets/overlays/nes.svg', console: null, hole: { x: 300, y: 60, w: 1320, h: 960 }, frame: { w: 1920, h: 1080 } }

const FIXED = {
  '/ready': { ready: true },
  '/systems': systems,
  '/playtime': playtime,
  '/catalog': catalog, '/catalog/busy': { busy: false }, '/catalog/ota/status': { enabled: false },
  '/bios': bios, '/bios/folder': { path: '/data/bios', rows: [{ file: 'strange.bin', outcome: 'unknown' }, { file: 'boot.bin', label: 'Boot ROM', system_label: 'PlayStation', outcome: 'filed' }] },
  '/standby': { state: 'active', enabled: true, screensaver_mins: 7, sleep_mins: 25, wake_settle_secs: 1.5 },
  '/power/state': { resting: false, sleeping: false, resumes: 0 },
  '/update/status': { running: false }, '/update/check': { update_available: true, current: '1.2.3', latest: '1.3.0' },
  '/settings/audio': { volume: 64, muted: false }, '/settings/audio/sinks': [{ id: '49', name: 'Living Room TV (HDMI)', default: true }, { id: '52', name: 'Invented Headset', default: false }],
  '/settings/audio/apps': [
    { id: 'nes', name: 'Meadow Quest', kind: 'game', volume: 70, muted: false, paused: true },
    { id: 'discord', name: 'Discord', kind: 'app', volume: 100, muted: false, paused: false },
    { id: 'other:Invented Radio', name: 'Invented Radio', kind: 'other', volume: 40, muted: true, paused: false },
  ],
  '/settings/display': { output: 'HDMI-1', modes: [[3840, 2160], [1920, 1080], [1280, 720]].map(([width, height]) => ({ width, height, rate: 60 })), current: { width: 1920, height: 1080, rate: 60 }, pending: false, revert_secs: 12 },
  '/settings/display/scale': { scale: 1, choices: [0.8, 0.9, 1, 1.1, 1.25] },
  '/settings/bluetooth/devices': [{ mac: PAD.id, name: PAD.name, connected: true, paired: true }, { mac: '02:00:00:00:00:02', name: 'Invented Headset', connected: false, paired: true }],
  '/settings/wifi/networks': NETWORKS.map(([ssid, signal, security], at) => ({ ssid, signal, secured: security !== 'Open', connected: !at })),
  '/settings/wifi/details': NETWORKS.map(([ssid, , security, channel, band, rate]) => ({ ssid, security, channel, band, rate })),
  '/settings/wifi/status': { connected: true, ssid: 'Invented Home', ip: '192.0.2.10', iface: 'wlan0', radio: true, scan: true, gateway: '192.0.2.1', dns: ['192.0.2.1'], mac: '02:00:00:00:00:10', ethernet: { connected: false, iface: '', ip: '' } },
  '/storage/volumes': { ok: true, volumes: [{ name: 'sdx1', device: '/dev/sdx1', label: 'Roms Disk', uuid: '0A1B-2C3D', fstype: 'exfat', size: '465.8G', mountpoint: '/run/media/Roms Disk', mounted: true, slug: 'roms-disk', stable_path: '/data/volumes/roms-disk', keeps_permissions: false, saves_warning: 'Keep saves on the internal disk.' }] },
  '/controllers/pads': { pads: [PAD, { ...PAD, id: 'f00d:0001', player: 2, name: 'Invented USB Pad', vendor: 'f00d', product: '0001', connection: 'USB', battery: null, known: 'unknown' }] },
  '/controllers/devices': { ok: true, devices: [{ system_id: 'dolphin', system_label: 'GameCube', vid_pid: '057e:0337', class: 'adapter', label: 'Invented Adapter', note: 'Plug the adapter in.', detected_as: '', status: 'absent' }] },
  '/controllers/autoconfig': { ok: true, enabled: true, packs: CONSOLES.slice(0, 4).map(([id, label]) => ({ id, label, enabled: true, effective: true, releasable: id !== 'dolphin' })) },
  '/controllers/mapping/saved': { ok: true, saved: [], file: '' },
  '/controllers/mapping/start': { ok: true, session: 's', controller: 'Invented USB Pad', vendor: 'f00d', product: '0001', guids: ['g'], nodes: ['n'], optional: [], steps: MAPPING_FIELDS.map(([field, kind, label]) => ({ field, kind, label })) },
  '/logs': { files: 6, bytes: 104250 }, '/discord': { enabled: false, signed_in: false, open: false },
  '/addons': [], '/addons/available': [],
}

function answer(path, query) {
  if (path in FIXED) return FIXED[path]
  if (path === '/themes') return themeIndex()
  if (path === '/profiles') return profiles()
  if (path === '/profiles/active') return profiles().profiles[0]
  if (path === '/games/session') return box.session
  if (path === '/games') return [...lists].flatMap(([id, games]) => games.map((game) => ({ system_id: id, ...game })))
  if (path === '/settings/wifi/portal') return { state: box.portal ? 'portal' : 'online', url: '' }
  if (path === '/sysinfo') return { ip: '192.0.2.10', web: 'http://192.0.2.10:8770', platform: box.platform, capabilities: { bezels: box.isBezel, restMode: true, wifi: true, desktop: true }, storage_used_gb: 200, storage_total_gb: 500, storage_free_gb: 300, version: '1.2.3', controllers: [{ name: 'pad', label: PAD.name, player: 1, level: 70, charging: false }], bios: { ok: false, systems: { pcsx2: 'absent' } } }
  if (path === '/standby/videos') {
    const stills = [...lists].flatMap(([id, games]) => games.slice(0, 4).map((game) => ({ system_id: id, filename: game.filename, display_name: game.display_name, system_name: systems.find((s) => s.id === id).label, last_played: null, media_type: 'screenshot-gameplay', url: `/api/covers/${id}/${encodeURIComponent(game.filename)}` })))
    return { videos: [], stills }
  }
  if (path === '/overlays/choices/nes' || path.startsWith('/overlays/choices/')) return { system_id: 'nes', rom: query.get('rom'), current: null, resolved: bezel, options: [{ id: 'a.png', label: 'Wooden cabinet', level: 'game', asset: bezel.asset }, { id: 'nes.png', label: 'nes', level: 'system', asset: bezel.asset }] }
  const [, group, id, rest, last] = path.split('/').map(decodeURIComponent)
  if (group === 'systems' && rest === 'games') return lists.get(id) ?? []
  if (group === 'systems' && !rest) return systems.find((system) => system.id === id)
  if (group === 'playtime' && id === 'system') return playtime.filter((row) => row.system_id === rest)
  if (group === 'playtime' && id === 'game') return playtime.find((row) => row.game_key === rest && (!query.get('system_id') || row.system_id === query.get('system_id'))) ?? { game_key: rest, system_id: '', total_secs: 0, session_count: 0, last_played: null }
  const title = (rest ?? '').replace(' (USA).rom', '')
  const meta = { found: true, title, description: 'An invented adventure across a quiet valley, with a lantern, a map and a very old dog.', year: '1994', genres: ['Adventure', 'Puzzle'], players: 2, rating: 'E', developer: 'Nobody Studio', publisher: 'No One', released: '1994-05-06', players_label: '1-2', score: 0.8, score_count: 41, classifications: { PEGI: '7' }, platform: id, requirements: {} }
  if (group === 'metadata') return meta
  if (group === 'media' && !last) return { found: true, available: true, source: 'screenscraper', matched_by: 'hash', meta, media: { 'fanart-background': { category: 'artwork', kind: 'image', region: 'us', cached: true }, 'screenshot-gameplay': { category: 'screenshot', kind: 'image', region: 'us', cached: true }, 'box-2d-back': { category: 'box', kind: 'image', region: 'us', cached: true } } }
  if (group === 'pergame') return { system_id: id, supported: true, why: null, gameId: 'DEMO00001', settings: {}, source: null, profile: { available: true, label: title, why: 'Without it the sky is missing.', emulator: '>=1.0', emulatorVersion: '1.2', inRange: true, applied: true, dismissed: false }, canOpenSettings: true }
}

function drawing(path, width, height) {
  const hue = createHash('md5').update(path).digest()[0] * 1.41
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}"><rect width="100%" height="100%" fill="hsl(${hue} 55% 38%)"/><circle cx="${width / 2}" cy="${height / 3}" r="${width / 5}" fill="hsl(${hue + 60} 70% 65%)"/><rect y="${height * 0.7}" width="100%" height="8" fill="#fff"/></svg>`
}

const BEZEL = '<svg xmlns="http://www.w3.org/2000/svg" width="1920" height="1080"><path fill-rule="evenodd" fill="#5a3a22" d="M0 0H1920V1080H0ZM300 60V1020H1620V60Z"/></svg>'

/** The files a pack ships, when the catalogue is there. */
function packFile(path) {
  const logo = path.match(/^\/assets\/logos\/(\w+)\.png$/)
  const art = path.match(/^\/api\/systems\/(\w+)\/art\/console$/)
  const file = logo ? join(box.catalog, logo[1], 'logo.png') : art ? join(box.catalog, art[1], 'art/console.webp') : ''
  return box.catalog && file && existsSync(file) ? file : ''
}

function page(path) {
  const own = { '/cover': 'cover.html', '/overlay': 'overlay.html' }[path]
  return join(box.dist, own && existsSync(join(box.dist, own)) ? own : 'index.html')
}

function fileOf(path) {
  if (path.startsWith('/themes/')) return join(box.themes, path.slice(8))
  const file = join(box.dist, path)
  return path !== '/' && extname(path) && existsSync(file) ? file : page(path)
}

function serve(request, response) {
  const { pathname, searchParams } = new URL(request.url, 'http://box')
  const path = decodeURIComponent(pathname)
  const send = (type, body, status = 200) => response.writeHead(status, { 'content-type': type, 'cache-control': 'no-store' }).end(body)
  box.requests.push(request.url)
  const pack = packFile(path)
  if (pack) return send(TYPES[extname(pack)], readFileSync(pack))
  if (path.startsWith('/assets/overlays/')) return path.includes('gone') ? send('text/plain', '', 404) : send(TYPES['.svg'], BEZEL)
  if (path.startsWith('/assets/logos/')) return send(TYPES['.svg'], drawing(path, 200, 200))
  if (path.startsWith('/api/covers/') || /^\/covers\//.test(path)) return send(TYPES['.svg'], drawing(path, 300, 420))
  if (/^\/api\/(media\/.+\/media\/|systems\/\w+\/art)/.test(path)) return send(TYPES['.svg'], drawing(path, 640, 360))
  if (path.startsWith('/api/')) {
    const body = request.method === 'GET' || path.endsWith('/mapping/start') ? answer(pathname.slice(4), searchParams) : { ok: true }
    if (!body) console.log(`   no answer: ${request.method} ${path}`)
    return send('application/json', JSON.stringify(body ?? { detail: 'Not Found' }), body ? 200 : 404)
  }
  const file = fileOf(path)
  return existsSync(file) ? send(TYPES[extname(file)] ?? 'application/octet-stream', readFileSync(file)) : send('text/plain', '', 404)
}

const sockets = new Set()

/** An event to every page, as `/ws` sends them. */
export function say(event, data = {}) {
  const text = Buffer.from(JSON.stringify({ event, data }))
  const head = text.length < 126 ? Buffer.from([0x81, text.length]) : Buffer.from([0x81, 126, text.length >> 8, text.length & 255])
  for (const socket of sockets) socket.write(Buffer.concat([head, text]))
}

export function startBox() {
  const server = createServer(serve)
  server.on('upgrade', (request, socket) => {
    const key = createHash('sha1').update(`${request.headers['sec-websocket-key']}258EAFA5-E914-47DA-95CA-C5AB0DC85B11`).digest('base64')
    socket.write(`HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${key}\r\n\r\n`)
    if (!request.url.startsWith('/ws')) return
    sockets.add(socket)
    socket.on('error', () => {}).on('close', () => sockets.delete(socket)).on('data', () => {})
  })
  return new Promise((done) => server.listen(0, '127.0.0.1', () => done(`http://127.0.0.1:${server.address().port}`)))
}
