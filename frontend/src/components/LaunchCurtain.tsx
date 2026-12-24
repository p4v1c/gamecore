/**
 * The launch curtain: black over the interface from the press until the new
 * session's window is up.
 *
 * The pad is already locked (a session owns the screen) and the interface
 * stays shown under this, so nothing flashes while the app starts; the shell
 * hides it only once the backend has the app's window in front
 * (`game:presented`, hooks/useSessionScreen.ts). Drawn by the host, over every
 * theme: a theme's own launch ceremony plays before the launch is sent.
 */
import { useEffect } from 'react'
import { useStore } from '../store'

export default function LaunchCurtain() {
  const awaiting = useStore(s => s.awaitingWindow)
  const playing = useStore(s => s.sessionGameKey !== null)
  const ceremony = useStore(s => s.transition === 'launch')
  const app = playing && !!awaiting
  // A game's launch has its theme's ceremony, over at the launch reply. Black
  // at once from there: its window may be seconds away, and the library would
  // show again under a launch cover still waiting for its art. The cover too:
  // the emulator's window comes up between the two.
  const game = playing && awaiting === '' && !ceremony
  useEffect(() => { if (game) window.gamecore?.coverFill?.() }, [game])
  if (!app && !game) return null
  return (
    <div
      data-testid="launch-curtain"
      role="status"
      aria-live="polite"
      style={{
        position: 'fixed', inset: 0, zIndex: 950, background: '#000', cursor: 'none',
        display: 'grid', placeItems: 'center',
        animation: app ? 'gc-launch-curtain-in 180ms ease-out both' : undefined,
      }}
    >
      <style>{`@keyframes gc-launch-curtain-in { from { opacity: 0 } to { opacity: 1 } }
        @media (prefers-reduced-motion: reduce) { [data-testid="launch-curtain"] { animation: none !important } }`}</style>
      {app && (
        <div style={{ fontFamily: 'var(--gc-font-ui)', fontSize: 32, fontWeight: 600, color: '#fff' }}>
          Starting {awaiting}
        </div>
      )}
    </div>
  )
}
