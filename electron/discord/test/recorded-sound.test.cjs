'use strict'
/**
 * The sound of a shared screen, on its way from the recorder to the page. The
 * recorder is a real process of ours; Windows' own part needs a sound card, and
 * is heard on a machine (docs/architecture/discord.md).
 */
const assert = require('node:assert/strict')
const { EventEmitter } = require('node:events')
const { readFileSync } = require('node:fs')
const path = require('node:path')
const { test } = require('node:test')
const vm = require('node:vm')

const { CHANNEL, wholeFrames, shareSound } = require('../recorded-sound.js')
const preload = readFileSync(path.join(__dirname, '../page-sound.js'), 'utf8')

const until = async (condition, what) => {
  for (let i = 0; !condition(); i++) { assert.ok(i < 500, `never happened: ${what}`); await new Promise((done) => setTimeout(done, 10)) }
}

// spec 09 R82
test('sound cut anywhere on its way still goes on in whole frames', () => {
  const sent = []
  const take = wholeFrames((sound) => sent.push(...sound))
  const all = Array.from({ length: 24 }, (_, i) => i)
  for (const [from, to] of [[0, 3], [3, 4], [4, 5], [5, 14], [14, 24]]) {
    take(Buffer.from(all.slice(from, to)))
    assert.equal(sent.length % 4, 0)
  }
  assert.deepEqual(sent, all)
})

/** One share, recorded by `script` in place of `gamecore share-sound`. */
async function share(script, page = { postMessage(...said) { this.said = said } }, program = process.execPath) {
  const ours = Object.assign(new EventEmitter(), { sent: [], start() {}, postMessage(m) { this.sent.push(m) }, close() { this.closed = true } })
  class MessageChannelMain { port1 = ours; port2 = 'the page\'s end' }
  await shareSound({ command: JSON.stringify([program, '-e', script]), MessageChannelMain })(page)
  return { ours, page }
}

// spec 09 R82
test('the page is given the sound once there is some, and closing it ends the recording', async () => {
  // Prints the process it was told to leave out, then goes on for ever.
  const { ours, page } = await share('process.stdout.write(process.argv[1].padStart(8)); setInterval(() => {}, 1000)')
  assert.deepEqual(page.said, [CHANNEL, null, ['the page\'s end']])
  assert.equal(Number(Buffer.concat(ours.sent)), process.pid)
  assert.ok(!ours.closed)
  ours.emit('close')
  await until(() => ours.closed, 'the end of the recorder')
})

// spec 09 R82
test('no recording: the page is told, and does not wait for one', async () => {
  for (const program of [process.execPath, 'no-such-program']) {
    const { page } = await share('process.exit(1)', undefined, program)
    assert.deepEqual(page.said, [CHANNEL, null, []], program)
  }
  const page = { postMessage(...said) { this.said = said } }
  await shareSound({ command: undefined })(page)
  assert.deepEqual(page.said, [CHANNEL, null, []], 'the server does not know where it is')
})

// spec 09 R82
test('a page that is gone leaves no recorder behind', async () => {
  const { ours } = await share('process.stdout.write("1234"); setInterval(() => {}, 1000)', { postMessage() { throw new Error('disposed') } })
  await until(() => ours.closed, 'the end of the recorder')
})

/** Discord's page, with what page-sound.js adds to it. `gives` answers a capture. */
function discordPage(gives) {
  const heard = {}
  const written = []
  let over = false
  const page = {
    console, setTimeout, process: { platform: 'win32' }, location: { hostname: 'discord.com', origin: 'https://discord.com' }, document: {},
    navigator: { mediaDevices: { getDisplayMedia: gives } },
    addEventListener: (name, fn) => { heard[name] = fn },
    MediaStreamTrackGenerator: class { kind = 'audio'; writable = { getWriter: () => ({ write: async (s) => { if (over) throw new Error('Stream closed'); written.push(s) } }) } },
    AudioData: class { constructor(said) { Object.assign(this, said) } },
  }
  let relay
  page.window = page.top = page
  page.postMessage = (data, _origin, ports) => heard.message({ source: vm.runInContext('window', context), data, ports, stopImmediatePropagation() {} })
  const context = vm.createContext(page)
  page.require = () => ({
    ipcRenderer: { on: (channel, fn) => { if (channel === CHANNEL) relay = fn }, sendToHost() {} },
    webFrame: { executeJavaScript: (code) => vm.runInContext(code, context) },
  })
  vm.runInContext(preload, context)
  return { media: page.navigator.mediaDevices, written, give: (...ports) => relay({ ports }), stop: () => { over = true } }
}
const port = () => ({ close() { this.closed = true } })
const stream = () => ({ tracks: ['video'], addTrack(t) { this.tracks.push(t.kind) } })

// spec 09 R82
test('what Discord captures has the sound in it, until the share stops', async () => {
  const end = port()
  const page = discordPage(async () => { page.give(end); return stream() })
  assert.deepEqual((await page.media.getDisplayMedia({ audio: true })).tracks, ['video', 'audio'])
  for (let i = 0; i < 2; i++) end.onmessage({ data: Buffer.alloc(1920) })
  assert.deepEqual(page.written.map((s) => [s.numberOfFrames, s.numberOfChannels, s.timestamp]), [[480, 2, 0], [480, 2, 10000]])
  page.stop()
  end.onmessage({ data: Buffer.alloc(1920) })
  await until(() => end.closed, 'the end of the recording')
})

// spec 09 R82
test('without sound, not asked for or not to be had, the screen is still shared', async () => {
  const page = discordPage(async () => { page.give(); return stream() })
  assert.deepEqual((await page.media.getDisplayMedia({ audio: true })).tracks, ['video'])
  assert.deepEqual((await page.media.getDisplayMedia()).tracks, ['video'])
})

// spec 09 R82
test('a capture that fails, or a sound that comes too late, leaves no recording open', async () => {
  const refused = port()
  const page = discordPage(async () => { page.give(refused); throw new Error('NotAllowedError') })
  await assert.rejects(page.media.getDisplayMedia({ audio: true }), /NotAllowed/)
  await until(() => refused.closed, 'closed after the refusal')

  const late = port()
  const slow = discordPage(async () => stream())
  assert.deepEqual((await slow.media.getDisplayMedia({ audio: true })).tracks, ['video'])
  slow.give(late)
  await until(() => late.closed, 'closed although nobody waited any more')
})
