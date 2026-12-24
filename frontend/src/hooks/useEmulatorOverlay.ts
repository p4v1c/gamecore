import { useEffect } from 'react'
import { useStore } from '../store'
import { syncSession } from './useWebSocket'

/**
 * The bezel window, kept in step with the session on the screen.
 *
 * It follows `sessionGameKey`, null on suspend, rather than the raw events: one
 * subscription covers start, suspend, resume, swap and end, and cannot drift
 * from the input guard. Who owns the screen is told apart, for a game without a
 * bezel too: `useSessionScreen`.
 */
export function useEmulatorOverlay(): void {
  useEffect(() => {
    // `overlayStart` counts its calls: said on a change, not on a store write.
    let shown: { key: string; system: string } | null = null

    const sync = () => {
      const { sessionGameKey, sessionSystemId } = useStore.getState()
      const next = sessionGameKey && sessionSystemId
        ? { key: sessionGameKey, system: sessionSystemId }
        : null
      if (shown?.key === next?.key && shown?.system === next?.system) return
      // The old one first: a swap changes both at once.
      if (shown) window.gamecore?.overlayStop?.(shown.system)
      shown = next
      // The key is the ROM's file name, which picks this game's bezel in a pack.
      if (next) window.gamecore?.overlayStart?.(next.system, next.key)
    }

    sync()
    const off = useStore.subscribe(sync)

    // A hidden bezel is no proof that the game ended: the box is asked.
    window.gamecore?.onOverlayHide?.(() => { void syncSession() })
    return off
  }, [])
}
