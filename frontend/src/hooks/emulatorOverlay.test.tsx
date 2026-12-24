import { act, cleanup, render } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { useStore, type BackgroundSession } from '../store'
import { useEmulatorOverlay } from './useEmulatorOverlay'

const heard = vi.hoisted(() => new Map<string, (data: unknown) => void>())
vi.mock('./useWebSocket', () => ({
  onWsEvent: (name: string, act: (data: unknown) => void) => { heard.set(name, act); return () => heard.delete(name) },
}))

const HELD: BackgroundSession = { gameKey: 'Zelda.iso', systemId: 'dolphin', session: 1, kind: 'game' }
const PLAYING = { sessionGameKey: 'Zelda.iso', sessionSystemId: 'dolphin' }
const SUSPENDED = { sessionGameKey: null, sessionSystemId: null, backgroundSessions: [HELD] }

const Host = () => { useEmulatorOverlay(); return null }
const setState = (state: Parameters<typeof useStore.setState>[0]) => act(() => { useStore.setState(state) })
const shell = { overlayShow: vi.fn(), overlayFocus: vi.fn(), overlayStop: vi.fn() }

beforeEach(() => {
  ;(window as unknown as { gamecore: unknown }).gamecore = shell
  render(<Host />)
})
afterEach(() => {
  cleanup()
  delete (window as unknown as { gamecore?: unknown }).gamecore
  useStore.setState({ sessionGameKey: null, sessionSystemId: null, backgroundSessions: [] })
  vi.clearAllMocks()
})

it('passes to the shell what the server says of the bezel', () => {
  const data = { system_id: 'dolphin', asset: '/assets/overlays/dolphin/Zelda.png', source: 'game', rect: { x: 240, y: 0, w: 1440, h: 1080 }, space: { w: 1920, h: 1080 } }
  heard.get('bezel:show')?.(data)
  heard.get('bezel:focus')?.({ active: false })
  expect(shell.overlayShow).toHaveBeenCalledWith(data)
  expect(shell.overlayFocus).toHaveBeenCalledWith(false)
  expect(shell.overlayStop).not.toHaveBeenCalled()
  heard.get('bezel:stop')?.({})
  expect(shell.overlayStop).toHaveBeenCalledTimes(1)
})

it('comes down when the game is suspended or replaced, whatever the server says', () => {
  setState(PLAYING)
  expect(shell.overlayStop).not.toHaveBeenCalled()
  setState(SUSPENDED)
  expect(shell.overlayStop).toHaveBeenCalledTimes(1)
  setState(PLAYING)
  setState({ sessionGameKey: 'stremio', sessionSystemId: 'stremio' })
  expect(shell.overlayStop).toHaveBeenCalledTimes(2)
})

// spec 10 R12
it('is left alone when only the background list changes', () => {
  setState({ ...PLAYING, backgroundSessions: [{ ...HELD, gameKey: 'other.iso', session: 2 }] })
  setState({ backgroundSessions: [] })
  expect(shell.overlayStop).not.toHaveBeenCalled()
})
