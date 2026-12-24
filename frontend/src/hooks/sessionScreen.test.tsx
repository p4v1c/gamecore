/**
 * Who owns the screen: the session or the interface.
 *
 * A resumed game maps no new window: its window is already there, under the
 * interface. If nothing hides GameCore, the game comes back invisible.
 */
import { render, act, cleanup } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { AWAIT_WINDOW_MAX_MS, useSessionScreen } from './useSessionScreen'
import { applySessionState } from './useWebSocket'
import { useStore, type BackgroundSession } from '../store'

const HELD: BackgroundSession = {
  gameKey: 'Zelda.iso', systemId: 'dolphin', session: 1, kind: 'game' }

const Host = () => { useSessionScreen(); return null }

let screenClaim: ReturnType<typeof vi.fn>

function mount() {
  screenClaim = vi.fn()
  ;(window as unknown as { gamecore: unknown }).gamecore = { sessionScreen: screenClaim }
  return render(<Host />)
}

const setState = (s: Parameters<typeof useStore.setState>[0]) =>
  act(() => { useStore.setState(s) })

afterEach(() => {
  cleanup()
  delete (window as unknown as { gamecore?: unknown }).gamecore
  useStore.setState({ sessionGameKey: null, sessionSystemId: null,
                      backgroundSessions: [], discordOpen: false })
  vi.restoreAllMocks()
})

describe('who owns the screen', () => {
  // First: nothing has said yet, in this file, what the backend runs.
  // spec 10 R11
  it('says nothing before the backend has: the page may load again under a running game', () => {
    mount()
    setState({ modalDepth: 0 })
    expect(screenClaim).not.toHaveBeenCalled()
    act(() => applySessionState({}))
    expect(screenClaim.mock.calls).toEqual([[false]])
  })

  it('tells the shell to get out of the way when a game is on screen', () => {
    mount()
    setState({ sessionGameKey: 'Zelda.iso', sessionSystemId: 'dolphin' })
    expect(screenClaim).toHaveBeenCalledWith(true)
  })

  it('gives the screen back when the game is suspended', () => {
    mount()
    setState({ sessionGameKey: 'Zelda.iso', sessionSystemId: 'dolphin' })
    screenClaim.mockClear()
    setState({ sessionGameKey: null, sessionSystemId: null,
               backgroundSessions: [HELD] })
    expect(screenClaim).toHaveBeenCalledWith(false)
  })

  it('claims it again on resume', () => {
    mount()
    setState({ sessionGameKey: null, sessionSystemId: null,
               backgroundSessions: [HELD] })
    screenClaim.mockClear()
    setState({ sessionGameKey: 'Zelda.iso', sessionSystemId: 'dolphin',
               backgroundSessions: [] })
    expect(screenClaim).toHaveBeenCalledWith(true)
  })

  // spec 10 R12
  it('says it once per change, not once per store write', () => {
    mount()
    setState({ sessionGameKey: 'Zelda.iso', sessionSystemId: 'dolphin' })
    screenClaim.mockClear()
    setState({ backgroundSessions: [HELD] })
    setState({ modalDepth: 1 })
    expect(screenClaim).not.toHaveBeenCalled()
  })

  it('gives the screen back when the shell unmounts it', () => {
    const r = mount()
    setState({ sessionGameKey: 'Zelda.iso', sessionSystemId: 'dolphin' })
    screenClaim.mockClear()
    r.unmount()
    expect(screenClaim).toHaveBeenCalledWith(false)
  })

  it('works on a shell without the bridge', () => {
    delete (window as unknown as { gamecore?: unknown }).gamecore
    render(<Host />)
    setState({ sessionGameKey: 'Zelda.iso', sessionSystemId: 'dolphin' })
  })
})

describe('the interface stays where it was while Discord is open', () => {
  // spec 10 R15
  it('hidden over a suspended game, until Discord closes', () => {
    mount()
    setState({ sessionGameKey: 'Zelda.iso', sessionSystemId: 'dolphin' })
    setState({ discordOpen: true })
    setState({ sessionGameKey: null, sessionSystemId: null, backgroundSessions: [HELD] })
    // Shown now, it would cover Discord and ignore the pad.
    expect(screenClaim).toHaveBeenLastCalledWith(true)
    setState({ discordOpen: false })
    expect(screenClaim).toHaveBeenLastCalledWith(false)
  })

  it('on the screen when Discord opens from it', () => {
    mount()
    setState({ discordOpen: true })
    // Hidden now, it would leave a bare desktop until Discord's window comes.
    expect(screenClaim).not.toHaveBeenCalledWith(true)
  })
})

describe('a launch hands the screen over once its window is up', () => {
  afterEach(() => { useStore.setState({ awaitingWindow: null }); vi.useRealTimers() })

  // spec 10 R13
  it('keeps the interface shown while the new window is awaited', () => {
    mount()
    setState({ sessionGameKey: 'steam', sessionSystemId: 'steam', awaitingWindow: 'Steam' })
    expect(screenClaim).not.toHaveBeenCalledWith(true)
    setState({ awaitingWindow: null })            // game:presented
    expect(screenClaim).toHaveBeenLastCalledWith(true)
  })

  // spec 10 R13
  it('hands over anyway when the presented event never comes', () => {
    vi.useFakeTimers()
    mount()
    setState({ sessionGameKey: 'steam', sessionSystemId: 'steam', awaitingWindow: 'Steam' })
    act(() => { vi.advanceTimersByTime(AWAIT_WINDOW_MAX_MS) })
    expect(useStore.getState().awaitingWindow).toBeNull()
    expect(screenClaim).toHaveBeenLastCalledWith(true)
  })
})
