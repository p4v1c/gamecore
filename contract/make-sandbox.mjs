// Make a player's folder full of invented things: `node contract/make-sandbox.mjs <new folder> [--system linux|windows] [--large]`.
//
// <folder>/data is GAMECORE_DATA, <folder>/home the account's home, <folder>/code what the code root
// needs besides the program (VERSION, a tiny frontend/dist). Same input, same bytes.
import { cpSync, existsSync, mkdirSync, readFileSync, readdirSync, realpathSync, statSync, utimesSync, writeFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { parseArgs } from 'node:util'
import { crc32, deflateSync } from 'node:zlib'

const TEMPLATE = join(dirname(fileURLToPath(import.meta.url)), 'sandbox')
const LARGE_LIBRARY = 2000
export const FILE_DATE = new Date('2025-01-02T03:04:05Z') // far from "now", so a recording keeps it

const NES_GAMES = [
  'Meadow Quest (USA).nes', 'Meadow Quest 2 - The Return (Europe) (Rev 1).nes', 'Pixel Harbour (Japan).nes',
  'Ésprit du Vent (France).nes', 'The Lantern (USA, Europe) [!].nes', 'UPPER.NES', '.hidden.nes', 'readme.txt',
  'more/Inner Game (USA).nes',
]
const OLD_DISC_FILES = [
  'Comet Run (USA) (Track 1).bin', 'Lonely Track (USA).bin', 'Two Moons (Disc 1).chd', 'Two Moons (Disc 2).chd',
]

function write(path, content) {
  mkdirSync(dirname(path), { recursive: true })
  writeFileSync(path, content)
}

/** A PNG of one colour; `hole` is a transparent rectangle, as a bezel has. */
export function png(width, height, [red, green, blue], hole = null) {
  const chunk = (type, data) => {
    const body = Buffer.concat([Buffer.from(type, 'latin1'), data])
    const size = Buffer.alloc(4), sum = Buffer.alloc(4)
    size.writeUInt32BE(data.length)
    sum.writeUInt32BE(crc32(body))
    return Buffer.concat([size, body, sum])
  }
  const header = Buffer.alloc(13)
  header.writeUInt32BE(width, 0)
  header.writeUInt32BE(height, 4)
  header.set([8, 6, 0, 0, 0], 8) // 8 bits, RGBA
  const rows = Buffer.alloc((width * 4 + 1) * height)
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const inside = hole && x >= hole.x && x < hole.x + hole.w && y >= hole.y && y < hole.y + hole.h
      rows.set([red, green, blue, inside ? 0 : 255], y * (width * 4 + 1) + 1 + x * 4)
    }
  }
  const signature = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a])
  return Buffer.concat([signature, chunk('IHDR', header), chunk('IDAT', deflateSync(rows)), chunk('IEND', Buffer.alloc(0))])
}

/** A PARAM.SFO: the file in which a disc of that family says its name and number. */
export function sfo(fields) {
  const entries = Object.entries(fields).sort(([a], [b]) => (a < b ? -1 : 1))
  const keys = Buffer.from(entries.map(([key]) => `${key}\0`).join(''))
  const keysAt = 20 + entries.length * 16
  const valuesAt = Math.ceil((keysAt + keys.length) / 4) * 4
  const index = Buffer.alloc(entries.length * 16)
  const values = []
  let key = 0, value = 0
  entries.forEach(([name, text], i) => {
    const bytes = Buffer.from(`${text}\0`), room = Math.ceil(bytes.length / 4) * 4
    index.writeUInt16LE(key, i * 16)
    index.writeUInt16LE(0x0204, i * 16 + 2) // UTF-8 text
    index.writeUInt32LE(bytes.length, i * 16 + 4)
    index.writeUInt32LE(room, i * 16 + 8)
    index.writeUInt32LE(value, i * 16 + 12)
    values.push(Buffer.concat([bytes, Buffer.alloc(room - bytes.length)]))
    key += name.length + 1
    value += room
  })
  const header = Buffer.alloc(20)
  header.write('\0PSF', 'latin1')
  ;[0x0101, keysAt, valuesAt, entries.length].forEach((number, i) => header.writeUInt32LE(number, 4 + i * 4))
  return Buffer.concat([header, index, keys, Buffer.alloc(valuesAt - keysAt - keys.length), ...values])
}

function writeGames(data, large) {
  const rom = (system, name) => write(join(data, 'emu', system, name), `invented game: ${name}\n`)
  NES_GAMES.forEach((name) => rom('nes', name))
  OLD_DISC_FILES.forEach((name) => rom('olddisc', name))
  rom('ppsspp', 'Meadow Racer (Europe).iso')
  rom('ppsspp', 'notes.txt')
  if (large) {
    for (let i = 1; i <= LARGE_LIBRARY; i++) rom('nes', `Invented Game ${String(i).padStart(4, '0')} (${i % 2 ? 'USA' : 'Europe'}).nes`)
  }
  const disc = join(data, 'emu/demostation/DEMO00001-Meadow Tales/PS3_GAME')
  write(join(disc, 'PARAM.SFO'), sfo({ CATEGORY: 'DG', TITLE: 'Meadow Tales', TITLE_ID: 'DEMO00001', VERSION: '01.00' }))
  write(join(disc, 'ICON0.PNG'), png(32, 18, [40, 120, 60]))
  mkdirSync(join(data, 'emu/demostation/No Identity'), { recursive: true })
}

function writePictures(data) {
  write(join(data, 'emu/covers/nes/Meadow Quest (USA).png'), png(30, 40, [200, 80, 40]))
  write(join(data, 'emu/covers/nes/Pixel Harbour (Japan).miss'), '{"tiers_tried": ["gamemedia", "names"]}')
  write(join(data, 'assets/logos/demoapp.png'), png(16, 16, [31, 111, 179]))
  write(join(data, 'assets/art/nes/console.png'), png(24, 12, [90, 90, 90]))
  write(join(data, 'assets/overlays/nes.png'), png(192, 108, [20, 20, 20], { x: 24, y: 0, w: 144, h: 108 }))
  write(join(data, 'assets/overlays/nes/Meadow Quest (USA).png'), png(192, 108, [60, 20, 20], { x: 30, y: 6, w: 132, h: 96 }))
  write(join(data, 'addons/demo-addon/bezels/Pixel Harbour (Japan).png'), png(192, 108, [20, 60, 20], { x: 24, y: 0, w: 144, h: 108 }))
}

function writeMedia(data) {
  const entry = join(data, 'emu/gamemedia/nes/meadow-quest-usa')
  write(join(entry, 'box-front.png'), png(30, 40, [200, 80, 40]))
  write(join(entry, 'screenshot.png'), png(32, 30, [80, 160, 220]))
  write(join(entry, 'video.mp4'), 'not a real film')
  const has = (file, category, kind) => ({ file, bytes: statSync(join(entry, file)).size, url: '', region: 'us', category, kind, ss_type: '' })
  write(join(entry, 'game.json'), JSON.stringify({
    system: 'nes', filename: 'Meadow Quest (USA).nes', key: 'meadow-quest-usa', found: true, source: 'screenscraper',
    matched_by: 'hash', game_id: '1234', scraped_at: '2025-01-02T03:04:05+00:00', lang: 'en',
    parsed: { title: 'Meadow Quest', region: 'us' },
    meta: { title: 'Meadow Quest', description: 'An invented adventure.', developer: 'Nobody', publisher: 'No One', released: '1990-05-06', genres: ['Adventure'], players: '1-2', rating: 0.8, platform: 'NES', year: '1990', rating_20: '16' },
    notes: [], cached: false,
    media: {
      'box-front': has('box-front.png', 'box', 'image'), screenshot: has('screenshot.png', 'screenshot', 'image'),
      video: has('video.mp4', 'video', 'video'),
      'box-3d': { deferred: true, url: 'https://media.invalid/box-3d.png', region: 'us', category: 'box', kind: 'image', ss_type: 'box-3D' },
      'box-back': { blank: true, url: '' },
    },
  }, null, 2))
  write(join(data, 'emu/metadata/nes/Meadow Quest (USA).json'), JSON.stringify({
    title: 'Meadow Quest', description: 'An invented adventure.', developer: 'Nobody', publisher: 'No One',
    released: '1990-05-06', genres: ['Adventure'], players: '1-2', rating: 0.8,
  }))
}

export function filesUnder(folder) {
  return readdirSync(folder, { recursive: true, withFileTypes: true })
    .filter((item) => item.isFile()).map((item) => join(item.parentPath, item.name))
}

/** Put the path of the invented game where the templates name it. */
function fillTokens(data, game) {
  const inJson = (text) => JSON.stringify(text).slice(1, -1)
  for (const file of filesUnder(join(data, 'config')).filter((name) => name.endsWith('.json'))) {
    const text = readFileSync(file, 'utf8')
    if (text.includes('@GAME')) writeFileSync(file, text.replaceAll('@GAME_ARGS@', inJson(game.args)).replaceAll('@GAME@', inJson(game.path)))
  }
}

/**
 * @param {string} out a folder that does not exist yet
 * @param {{system?: 'linux'|'windows', large?: boolean, game?: {path: string, args: string}}} options
 *   `game` is the program behind the tiles that can be launched.
 */
export function makeSandbox(out, { system = process.platform === 'win32' ? 'windows' : 'linux', large = false, game = { path: '/nowhere/game', args: '' } } = {}) {
  if (existsSync(out)) throw new Error(`${out} already exists: give a new folder`)
  const data = join(out, 'data')
  for (const [from, to] of [['data', data], [system, data], ['code', join(out, 'code')], ['present', join(data, 'config')]]) {
    cpSync(join(TEMPLATE, from), to, { recursive: true })
  }
  fillTokens(data, game)
  writeGames(data, large)
  writePictures(data)
  writeMedia(data)
  write(join(out, 'home/demostation/bios/demo-boot.bin'), 'content')
  write(join(out, 'home/demostation/bios/wrong.bin'), 'another content')
  for (const file of filesUnder(out)) utimesSync(file, FILE_DATE, FILE_DATE)
  return { data, home: join(out, 'home'), code: join(out, 'code') }
}

// With `node -e`, the first argument is no program and may not exist.
if (existsSync(process.argv[1] ?? '') && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const { values, positionals } = parseArgs({ allowPositionals: true, options: { system: { type: 'string' }, large: { type: 'boolean' } } })
  if (positionals.length !== 1) {
    console.error('usage: node contract/make-sandbox.mjs <new folder> [--system linux|windows] [--large]')
    process.exit(2)
  }
  console.log(makeSandbox(resolve(positionals[0]), values).data)
}
