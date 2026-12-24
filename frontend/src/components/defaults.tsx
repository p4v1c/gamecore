/**
 * The default UI, re-exposed as prop-less surfaces.
 *
 * Theme surfaces take no props by contract — everything comes from the SDK —
 * but the components written before themes existed take handlers. These
 * wrappers close that gap, and they are what `sdk.defaults` hands to a theme
 * that wants to wrap the default look instead of replacing it.
 */
import { playSound } from '../lib/sounds'
import { useStore } from '../store'
import { launchAppSession, launchSession } from '../hooks/useWebSocket'
import { gateGameLaunch } from '../lib/launchGate'

import HomeScreen from './HomeScreen'
import LibraryScreen from './LibraryScreen'
import TopBar from './TopBar'
import Screensaver from './Screensaver'
import PowerModal from './modals/PowerModal'
import { VirtualKeyboard } from './ui/VirtualKeyboard'
import Toasts, { DefaultToastsView } from './ui/Toasts'
import { CrtStandby, GamepadModal, GamepadView, SettingsScreen } from './later'
import { onDemand } from '../lib/onDemand'
import type { createSettings as makeSettings } from '../settings/screen'
import DefaultShell from './DefaultShell'
import { Overlay, OverlayLabel, BackHeader } from './ui'

/** Launching lives here rather than in App so a prop-less surface can do it. */
export async function launchApp(system: { id: string; label?: string }): Promise<void> {
  // A second press, or one over a session, is not a second launch.
  if (useStore.getState().sessionGameKey) return
  playSound('launch')
  try {
    await launchAppSession(system.id, system.label || system.id)
  } catch (e) {
    console.error('Failed to launch app:', e)
  }
}

let gameLaunchPending = false

/** Launch a known ROM in place, without mounting or rescanning its library. */
export async function launchGame(
  game: { systemId: string; path: string; gameKey: string },
  ceremonyMs = 0,
): Promise<void> {
  if (gameLaunchPending || useStore.getState().sessionGameKey) return
  if (!game.path) throw new Error('This game has no ROM path. Reopen the Games tab.')
  gameLaunchPending = true
  try {
    const gated = gateGameLaunch(game.systemId, game.gameKey)
    const decision = typeof gated === 'string' ? gated : await gated
    if (decision !== 'launch') { gameLaunchPending = false; return }
  } catch (e) {
    gameLaunchPending = false
    throw e
  }
  useStore.getState().setTransition('launch')
  playSound('launch')
  try {
    // The emulator may take focus as soon as it spawns. Finish the theme's
    // handover first, including on the direct path that stays on Games.
    const hold = Number.isFinite(ceremonyMs) ? Math.max(0, Math.min(5000, ceremonyMs)) : 0
    if (hold > 0) await new Promise(resolve => setTimeout(resolve, hold))
    if (useStore.getState().transition !== 'launch') return
    await launchSession(game.systemId, game.path, game.gameKey)
  } finally {
    gameLaunchPending = false
    if (useStore.getState().transition === 'launch') useStore.getState().setTransition(null)
  }
}

export const DefaultHome = () => <HomeScreen onLaunchApp={launchApp} />
export const DefaultLibrary = () => <LibraryScreen />
export const DefaultScreensaver = () => <Screensaver />

/**
 * SDK 11. The CRT standby: a rendered room, the library's game clips on its
 * TV, the TV's light on the walls. A theme opts in by passing it as the
 * Shell's `screensaver`, with `skin` (a class for the caption's
 * `--crt-cap-*` variables) and `favourites` (`system_id:filename` keys).
 */
export { CrtStandby }

/**
 * SDK 12. Wakes the box on a mouse move or a key press while `stage` is not
 * 'off', for a theme drawing its own standby: the backend only hears pads.
 * Call it with `sdk.nav.use(s => s.standby)`.
 */
export { useLocalWake } from '../hooks/useLocalWake'

/** The modals close themselves through the store-independent callbacks App owns. */
export type CloseProps = { onClose: () => void }
export const DefaultPowerModal = ({ onClose }: CloseProps) => <PowerModal onClose={onClose} />
export const DefaultGamepadModal = ({ onClose }: CloseProps) => <GamepadModal onClose={onClose} />
/**
 * SDK 9. The controller screen's markup, for a theme to dress rather than
 * rewrite: pass it the `gamepadView` props plus `skin` (a class on the scrim).
 */
export { GamepadView }

export type TopBarProps = { onSettings: () => void; onPower: () => void }
export const DefaultTopBar = ({ onSettings, onPower }: TopBarProps) => (
  <TopBar onSettings={onSettings} onPower={onPower} />
)

export const DefaultKeyboard = VirtualKeyboard

/**
 * The settings screen and the power menu, as factories.
 *
 * Not components: both are `(sdk) => Component`, because they are written in
 * the theme SDK's own idiom — `sdk.ui.html`, `sdk.api`, `sdk.input.onGp` — and
 * a theme passes its own sdk so the screen talks to the box through it.
 *
 * They used to live in `config/themes/_shared/` and be imported by relative
 * path from each theme. That made them a delivery problem (an update
 * only ships a theme directory whose `version` moved, and a fix here twice
 * failed to reach the box because nobody bumped it) and a safety problem (the
 * built-in UI is safe mode's fallback, and could not depend on a directory
 * shipped over the air). In the bundle they are simply always there.
 *
 * They carry no colour. `settings.css` gives the built-in UI its palette;
 * a theme's own stylesheet gives it theirs.
 */
export const createSettings = (...theme: Parameters<typeof makeSettings>) =>
  onDemand<{ onClose: () => void; initialCategory?: string }>(() =>
    import('../settings/screen').then(m => m.createSettings(...theme)))
export { createPowerView } from '../settings/power'
export { createWhoIsPlaying } from '../settings/whoIsPlaying'

/** The whole default frontend. Render it with overrides to change one screen. */
export const Shell = DefaultShell

/** The container and the headers of a page of its own, with the width and scroll of the built-in ones. */
export const SettingsOverlay = Overlay
export const Label = OverlayLabel
export const BackBar = BackHeader

/** The settings screen, the same one the bundled themes draw. */
export const DefaultSettings = ({ onClose }: CloseProps) => <SettingsScreen onClose={onClose} />

/** Names of older SDKs, for the themes that built a menu of their own: each opens that screen, on its page. */
export const DefaultSettingsList = DefaultSettings

type PageProps = CloseProps & { onBack?: () => void }
const settingsPage = (category: string) => ({ onClose, onBack = onClose }: PageProps) =>
  <SettingsScreen onClose={onBack} initialCategory={category} />

export const DefaultSettingsPages = {
  wifi: settingsPage('wifi'),
  audio: settingsPage('audio'),
  bluetooth: settingsPage('bluetooth'),
  standby: settingsPage('system'),
  themes: settingsPage('themes'),
  update: settingsPage('system'),
  desktop: ({ onClose, onBack = onClose }: PageProps) => <PowerModal onClose={onBack} />,
  catalog: settingsPage('catalog'),
  bios: settingsPage('bios'),
  storage: settingsPage('system'),
}

export const SETTINGS_PAGE_IDS = Object.keys(DefaultSettingsPages)

/** Nothing behind and nothing on top, unless a theme says otherwise. */
export const DefaultBackground = () => null
export const DefaultDecor = () => null

/**
 * The notification stack.
 *
 * `DefaultToasts` is the whole thing, queue included — for a theme that writes
 * its own tree rather than rendering `Shell`, and would otherwise have no
 * notifications at all. `DefaultToastsView` is only the markup, for a theme
 * that wants the default look somewhere else on screen.
 */
export const DefaultToasts = Toasts
export const DefaultToastsMarkup = DefaultToastsView
