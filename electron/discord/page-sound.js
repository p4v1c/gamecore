'use strict'
// Runs in Discord's page. Discord asks for the sound of the screen it shares, and
// Chromium has none to give: it is made outside (main.js, soundOfThisPc) and added here,
// in the page's world. Without it the screen goes without sound.
const { ipcRenderer, webFrame } = require('electron')

// Must match SOURCE in pipewire-sound.js: Linux gives an input, found by its name.
const INPUT = 'GameCore share'
// Must match CHANNEL in recorded-sound.js: Windows gives a port.
const RECORDED = 'gamecore-share-sound'

if (window.top === window && /(^|\.)discord\.com$/.test(location.hostname)) {
  if (process.platform === 'linux') {
    webFrame.executeJavaScript(`(${withInput})(navigator.mediaDevices, '${INPUT}')`)
  } else {
    webFrame.executeJavaScript(`(${withRecording})(navigator.mediaDevices, '${RECORDED}')`)
    ipcRenderer.on(RECORDED, (e) => window.postMessage(RECORDED, location.origin, e.ports))
  }
}

function withInput(media, SOUND) {
  if (!media || !media.getDisplayMedia) return
  const capture = media.getDisplayMedia.bind(media)
  const list = media.enumerateDevices.bind(media)
  const find = async () => (await list()).find(d => d.kind === 'audioinput' && d.label === SOUND)
  const ask = media.getUserMedia.bind(media)
  // Not offered as a microphone. With no other one, "Default" is that input too,
  // and the voice would send the game a second time.
  const isInput = d => d.kind === 'audioinput'
  media.enumerateDevices = async () => {
    const rest = (await list()).filter(d => d.label !== SOUND)
    return rest.some(d => isInput(d) && d.deviceId !== 'default') ? rest : rest.filter(d => !isInput(d))
  }
  media.getUserMedia = async (wanted) => {
    if (wanted?.audio && !(await media.enumerateDevices()).some(isInput)) throw new DOMException('Requested device not found', 'NotFoundError')
    return ask(wanted)
  }

  media.getDisplayMedia = async (wanted = {}) => {
    const stream = await capture(wanted)
    if (!wanted.audio || stream.getAudioTracks().length) return stream
    try {
      // Chromium hears of a new input a moment after it is there.
      let input = await find()
      for (let i = 0; !input && i < 10; i++) { await new Promise(done => setTimeout(done, 100)); input = await find() }
      if (!input) return stream
      const sound = await ask({ audio: { deviceId: { exact: input.deviceId }, channelCount: 2,
        echoCancellation: false, noiseSuppression: false, autoGainControl: false } })
      sound.getAudioTracks().forEach(track => stream.addTrack(track))
    } catch (error) { console.warn('[gamecore] shared without sound:', error) }
    return stream
  }
}

function withRecording(media, CHANNEL) {
  if (!media || !media.getDisplayMedia) return
  const capture = media.getDisplayMedia.bind(media)
  let given = () => {}
  addEventListener('message', (e) => {
    if (e.source !== window || e.data !== CHANNEL) return
    e.stopImmediatePropagation()
    given(e.ports[0])
  }, true)

  // Must match platform/src/interface/sound_capture.rs: 48 kHz, 16 bits, left and right.
  const RATE = 48000, FRAME_BYTES = 4
  const play = (port) => {
    const track = new MediaStreamTrackGenerator({ kind: 'audio' })
    const out = track.writable.getWriter()
    let frames = 0
    port.onmessage = ({ data }) => {
      const numberOfFrames = data.byteLength / FRAME_BYTES
      const sound = new AudioData({ format: 's16', sampleRate: RATE, numberOfChannels: 2, numberOfFrames,
        timestamp: frames * 1e6 / RATE, data })
      frames += numberOfFrames
      // Refused once the share is over: closing the port ends the recording.
      out.write(sound).catch(() => port.close())
    }
    return track
  }

  media.getDisplayMedia = async (wanted = {}) => {
    if (!wanted.audio) return capture(wanted)
    const sound = new Promise((done) => { given = done })
    // Closed, not forgotten: the recording lasts as long as its port.
    const drop = () => { sound.then((port) => port?.close()) }
    const stream = await capture(wanted).catch((error) => { drop(); throw error })
    // Sent before the screen was, by another way: it may still be coming.
    const port = await Promise.race([sound, new Promise((done) => setTimeout(done, 1000))])
    if (port) stream.addTrack(play(port))
    else drop()
    return stream
  }
}
