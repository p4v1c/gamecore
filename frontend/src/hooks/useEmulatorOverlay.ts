import { useEffect } from 'react'
import { useStore } from '../store'
import { onWsEvent } from './useWebSocket'

/**
 * The bezel window: the server follows the game's window and says what to draw,
 * this page hears it and passes it to the shell, which opens no socket.
 *
 * It also comes down when the session leaves the screen, without waiting for
 * the server: closing it brings the interface back, and a frozen bezel would
 * hide it.
 */
export function useEmulatorOverlay(): void {
  useEffect(() => {
    let onScreen = useStore.getState().sessionGameKey
    const offs = [
      onWsEvent('bezel:show', (data: OverlayData) => window.gamecore?.overlayShow?.(data)),
      onWsEvent('bezel:focus', ({ active }: { active: boolean }) => window.gamecore?.overlayFocus?.(active)),
      onWsEvent('bezel:stop', () => window.gamecore?.overlayStop?.()),
      useStore.subscribe(({ sessionGameKey }) => {
        // On a change only: the store is written far more often.
        if (sessionGameKey === onScreen) return
        if (onScreen) window.gamecore?.overlayStop?.()
        onScreen = sessionGameKey
      }),
    ]
    return () => offs.forEach((off) => off())
  }, [])
}
