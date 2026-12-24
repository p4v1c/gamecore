// The screens to photograph, as what a player does. `press` sends a button, `take` names the picture.
import { box, say } from './box.mjs'

const SETTINGS_PAGES = 11

/** @param {{press: (names: string) => Promise<void>, take: (name: string) => Promise<void>, wait: (ms: number) => Promise<void>, run: (code: string) => Promise<unknown>}} page */
export async function walkInterface({ press, take, wait, run }) {
  await take('home')
  await press('right right down')
  await take('home-moved')
  await press('r1')
  await take('home-page-2')
  await press('l1 left left up')

  // The first console of the grid, whatever the theme draws: from the store's own way in.
  await press('right right right confirm')
  await wait(900)
  await take('confirm')
  await press('down down down')
  await wait(500)
  await take('confirm-moved')
  await press('menu')
  await wait(400)
  await take('menu-on-game')
  await press('back')
  await press('y')
  await take('sorted')
  await press('back back')
  await wait(400)

  await press('menu')
  await wait(500)
  for (let at = 0; at < SETTINGS_PAGES; at++) {
    await take(`settings-${String(at).padStart(2, '0')}`)
    await press('confirm')
    await wait(200)
    await take(`settings-${String(at).padStart(2, '0')}-inside`)
    await press('left')
    await run('document.activeElement?.blur?.()')
    await press('menu')
    await wait(150)
    await press('menu')
    await wait(400)
    for (let step = 0; step <= at; step++) await press('down')
  }
  await press('menu')
  await wait(300)

  await press('power')
  await take('power')
  await press('down confirm')
  await take('power-moved')
  await press('back back')
  await wait(300)

  await press('x')
  await wait(300)
  await take('controller')
  await run(`document.querySelector('.gcs-pad-map')?.click(); 0`)
  await wait(900)
  await take('mapping')
  // The wizard keeps every button for itself: its Cancel is for a mouse.
  await run(`[...document.querySelectorAll('button')].find((button) => /^Cancel$/.test(button.textContent))?.click(); 0`)
  await wait(300)
  await press('x')
  await wait(300)

  say('game:backgrounded', { state_snapshot: { background: [{ game_key: 'Meadow Quest (USA).rom', system_id: 'nes', session: 3, kind: 'game' }, { game_key: 'youtube', system_id: 'youtube', session: 4, kind: 'app' }] } })
  await wait(1600)
  await take('session-bar')
  await press('guide')
  await wait(400)
  await take('session-menu')
  await press('back')
  await wait(300)
  say('game:running', {})
  await wait(400)
  await take('session-gone')

  say('game:failed', { detail: 'The disk of this game is not there.' })
  say('bios:filed', { filed: [{ label: 'Boot ROM', system: 'PlayStation' }], attention: 1 })
  await wait(700)
  await take('toasts')
  await wait(9000)

  say('wifi:portal', { ssid: 'Hotel Invented' })
  await wait(300)
  await take('portal')
  await press('back')
  await wait(200)

  say('standby:screensaver')
  await wait(3500)
  await take('standby')
  say('standby:sleep')
  await wait(1200)
  await take('sleep')
  say('standby:exit')
  await wait(1200)
  await take('awake')
}

/** Pages of their own, and starts of another kind. `load` opens an address and waits for it. */
export async function walkStarts({ load, take, press, wait, run }) {
  await load('/', 300)
  await take('boot')
  box.profiles = 2
  await run('sessionStorage.clear()')
  await load('/', 7000)
  await take('who')
  await press('right confirm')
  await wait(500)
  box.profiles = 1
  await run('sessionStorage.clear()')
}

export async function walkWindows({ load, take, wait, tell }) {
  await load('/cover', 400)
  await take('cover-empty')
  await tell('coverGame', { system: 'nes', rom: 'Meadow Quest (USA).rom' })
  await wait(1500)
  await take('cover-game')
  await tell('coverLeave')
  await wait(1500)
  await take('cover-left')
  await load('/overlay', 400)
  await take('overlay-hidden')
  await tell('overlayWaiting')
  await wait(300)
  await take('overlay-waiting')
  const rect = { x: 300, y: 60, w: 1320, h: 960 }
  const space = { w: 1920, h: 1080 }
  await tell('overlayShow', { system_id: 'nes', asset: '/assets/overlays/nes.svg', rect, space })
  await wait(800)
  await take('overlay-shown')
  await tell('overlayShow', { system_id: 'nes', asset: '/assets/overlays/gone.svg', rect, space })
  await wait(800)
  await take('overlay-bars')
}
