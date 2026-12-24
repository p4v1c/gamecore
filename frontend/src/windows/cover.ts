/**
 * The launch cover, in the window the shell keeps over the emulator: the
 * game's key art or its box and one quiet ring, no name, no plate. Without
 * React: it is loaded beside the interface, and stays in memory with a game.
 *
 * The window is made once and reused: the game comes by `cover:game` (or the
 * address, in a browser) and `cover:reset` blanks the page between launches.
 * Invisible until its art is decoded, then one fade in (cover.css): until then
 * the ceremony stays on the screen, with the ring over it. It leaves like a
 * console: the art goes to black, then the black opens on the game.
 */
import type { GameMediaIndex } from '../api'
import { media } from '../api/media'
import './cover.css'

/** Key art first; a title screen is the last resort. */
const HERO_TYPES = ['fanart-background', 'screenshot-gameplay', 'screenshot-game-title']

export interface CoverArt {
  hero: string | null
  /** The box, drawn alone when the game has no key art. */
  jacket: string
}

export function coverArt(system: string, rom: string, index: GameMediaIndex | null): CoverArt {
  const hero = HERO_TYPES.find((type) => {
    const entry = index?.media?.[type]
    return entry && (!entry.kind || entry.kind === 'image')
  })
  return {
    hero: hero ? media.url(system, rom, hero) : null,
    jacket: `/api/covers/${system}/${encodeURIComponent(rom)}`,
  }
}

/** Resolves once `url` is decoded and ready to paint, false when it cannot load. */
function preload(url: string): Promise<boolean> {
  return new Promise((resolve) => {
    const img = new Image()
    img.onload = () => { img.decode().then(() => resolve(true), () => resolve(true)) }
    img.onerror = () => resolve(false)
    img.src = url
  })
}

/** The one picture to show, already decoded: one that came after the page is up
 *  would swap one screen for another in front of the player. */
async function picture(system: string, rom: string): Promise<{ className: string; src: string } | null> {
  const art = coverArt(system, rom, await media.list(system, rom).catch(() => null))
  if (art.hero && await preload(art.hero)) return { className: 'gc-cover-hero', src: art.hero }
  return await preload(art.jacket) ? { className: 'gc-cover-jacket', src: art.jacket } : null
}

/** Draws into `root`; returns what takes the page down. */
export function startCover(root: HTMLElement): () => void {
  const cover = document.createElement('div')
  cover.className = 'gc-cover'
  const ring = document.createElement('div')
  ring.className = 'gc-cover-spinner'
  ring.setAttribute('role', 'progressbar')
  ring.setAttribute('aria-label', 'Loading')

  /** Art that arrives for an earlier game is dropped. */
  let launch = 0
  const blank = () => {
    launch += 1
    cover.dataset.shown = '0'
    cover.dataset.leaving = '0'
    cover.replaceChildren()
  }
  const show = async (system: string, rom: string) => {
    blank()
    if (!ring.isConnected) root.append(ring)
    const mine = launch
    const found = await picture(system, rom)
    if (mine !== launch) return
    const art = document.createElement('div')
    art.className = 'gc-cover-art'
    if (found) art.append(Object.assign(document.createElement('img'), { ...found, alt: '' }))
    cover.append(art)
    cover.dataset.shown = '1'
  }

  blank()
  root.append(cover)
  const offs = [
    window.gamecore?.onCoverGame?.((game) => { void show(game.system ?? '', game.rom ?? '') }),
    window.gamecore?.onCoverLeave?.(() => { cover.dataset.leaving = '1' }),
    window.gamecore?.onCoverReset?.(() => { blank(); ring.remove() }),
  ]
  const asked = new URLSearchParams(window.location.search)
  if (asked.get('system')) void show(asked.get('system')!, asked.get('rom') ?? '')
  return () => {
    offs.forEach((off) => off?.())
    blank()
    root.replaceChildren()
  }
}
