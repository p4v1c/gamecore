'use strict'
/**
 * Windows: the sound of a shared screen, all that the console plays except Discord.
 *
 * Chromium can only take everything at once, the call included, and friends
 * would hear themselves. `gamecore share-sound` records the rest and prints it; it goes
 * through here to the page, where page-sound.js adds it to the shared screen.
 *
 * One recording for one share. When it cannot be made the screen is shared
 * without sound.
 */
const { spawn } = require('child_process')

// Must match RECORDED in page-sound.js.
const CHANNEL = 'gamecore-share-sound'
// Left and right, 16 bits each (platform/src/interface/sound_capture.rs).
const FRAME_BYTES = 4
// Its first sound came after 0.4 s in a slow machine.
const READY_MS = 5000

/** Whole frames only: one byte astray would turn all that follows into noise. */
function wholeFrames(send) {
  let rest = Buffer.alloc(0)
  return (chunk) => {
    const all = rest.length ? Buffer.concat([rest, chunk]) : chunk
    const whole = all.length - all.length % FRAME_BYTES
    rest = all.subarray(whole)
    if (whole) send(all.subarray(0, whole))
  }
}

/** @param command what records, from the server (backend/src/discord/share_sound.rs): its words, in JSON */
function shareSound({ command, MessageChannelMain }) {
  /** Resolves once `page` has been given its sound, or told there is none. */
  return (page) => new Promise((done) => {
    let helper = null
    let told = false
    const tell = (ports) => {
      if (told) return
      told = true
      clearTimeout(late)
      try { page.postMessage(CHANNEL, null, ports) } catch { helper?.kill() /* the page is gone */ }
      done()
    }
    const late = setTimeout(() => { helper?.kill(); tell([]) }, READY_MS)
    if (!command) return tell([])
    const { port1, port2 } = new MessageChannelMain()
    // Discord's own processes are this one and its children: left out.
    const [program, ...args] = [...JSON.parse(command), String(process.pid)]
    helper = spawn(program, args, { stdio: ['ignore', 'pipe', 'inherit'], windowsHide: true })
    helper.on('error', () => tell([]))
    helper.on('exit', () => { tell([]); port1.close() })
    helper.stdout.on('data', wholeFrames((sound) => { port1.postMessage(sound); tell([port2]) }))
    // The share is over, or its page is.
    port1.on('close', () => helper.kill())
    port1.start()
  })
}

module.exports = { CHANNEL, wholeFrames, shareSound }
