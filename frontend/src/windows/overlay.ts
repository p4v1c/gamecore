/**
 * The bezel around a game, in the shell's window over the emulator. Without
 * React, like the cover.
 *
 * The picture is the one the launch resolved to and comes with the event, never
 * built from the console. Black bars stand in for a picture that exists and is
 * not there yet, never for a game without a bezel: that one fills the screen.
 */
import '../tokens.css'
import '../fonts.css'
import './overlay.css'

/** The space every bezel was cut in. */
const REFERENCE = { w: 1920, h: 1080 }

type Hole = NonNullable<OverlayData['rect']>

const div = (className: string) => Object.assign(document.createElement('div'), { className })

/** In fractions of the space the hole was measured in: the window follows the screen, 4K too. */
function bars(hole: Hole, space: { w: number; h: number }): HTMLElement[] {
  const x = (length: number) => `${(length / space.w) * 100}%`
  const y = (length: number) => `${(length / space.h) * 100}%`
  const column = { left: x(hole.x), width: x(hole.w) }
  return [
    { top: '0', bottom: '0', left: '0', width: x(hole.x) },
    { top: '0', bottom: '0', left: x(hole.x + hole.w), right: '0' },
    { ...column, top: '0', height: y(hole.y) },
    { ...column, top: y(hole.y + hole.h), bottom: '0' },
  ].map((place) => {
    const bar = div('gc-bezel-bar')
    Object.assign(bar.style, place)
    return bar
  })
}

export function startOverlay(root: HTMLElement): void {
  const bezel = div('gc-bezel')
  let picture: HTMLImageElement | null = null
  let shown: OverlayData | null = null

  const draw = () => {
    const isLoaded = picture?.dataset.loaded !== undefined
    const space = shown?.space?.w && shown.space.h ? shown.space : REFERENCE
    const missing = picture && !isLoaded && shown?.rect ? bars(shown.rect, space) : []
    // The picture stays in place: taken out and put back, it would fade in again.
    if (picture && !picture.isConnected) bezel.replaceChildren(picture)
    bezel.querySelectorAll('.gc-bezel-bar').forEach((bar) => bar.remove())
    bezel.append(...missing)
  }

  const load = (address: string) => {
    const image = document.createElement('img')
    image.alt = ''
    image.draggable = false
    image.onload = () => { image.dataset.loaded = ''; if (image === picture) draw() }
    image.onerror = () => { delete image.dataset.loaded; if (image === picture) draw() }
    image.src = address
    return image
  }

  window.gamecore?.onOverlayShow?.((data) => {
    // Sent again at each new measure of the same game: a picture already there stays.
    if (!data.asset) picture = null
    else if (picture?.getAttribute('src') !== data.asset) picture = load(data.asset)
    shown = data
    if (!picture) bezel.replaceChildren()
    bezel.querySelector('.gc-bezel-waiting')?.remove()
    root.append(bezel)
    draw()
  })
  window.gamecore?.onOverlayWaiting?.(() => {
    picture = null
    const waiting = div('gc-bezel-waiting')
    waiting.textContent = 'Launching…'
    bezel.replaceChildren(waiting)
    root.append(bezel)
  })
  window.gamecore?.onOverlayHide?.(() => {
    picture = null
    bezel.remove()
    bezel.replaceChildren()
  })
}
