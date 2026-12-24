/**
 * Launching an app: the pad locks and the curtain goes up at the press, and a
 * refusal gives the interface back. The backend is a stubbed fetch.
 */
import { render, screen, cleanup, act } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { useStore, isPlaying } from '../store'
import { launchApp, launchGame } from './defaults'
import LaunchCurtain from './LaunchCurtain'

let answer: (r: { ok: boolean; status: number }) => void
let calls = 0

beforeEach(() => {
  calls = 0
  vi.stubGlobal('fetch', vi.fn(() => {
    calls += 1
    return new Promise(resolve => {
      answer = ({ ok, status }) => resolve({
        ok, status, statusText: ok ? 'OK' : 'Conflict',
        json: async () => (ok ? { ok: true } : { detail: 'A game is already running' }),
        text: async () => '',
      })
    })
  }))
  useStore.setState({ sessionGameKey: null, sessionSystemId: null, awaitingWindow: null })
})
afterEach(() => { cleanup(); vi.unstubAllGlobals() })

describe('an app launch', () => {
  it('locks the pad and shows the curtain before the backend answers', async () => {
    render(<LaunchCurtain />)
    let done: Promise<void> = Promise.resolve()
    act(() => { done = launchApp({ id: 'steam', label: 'Steam' }) })
    expect(isPlaying()).toBe(true)
    expect(screen.getByText('Starting Steam')).toBeTruthy()
    await act(async () => { answer({ ok: true, status: 200 }); await done })
    expect(isPlaying()).toBe(true)
    expect(screen.getByTestId('launch-curtain')).toBeTruthy()
  })

  // spec 10 R16
  it('a second press while launching sends nothing', async () => {
    const first = launchApp({ id: 'steam', label: 'Steam' })
    await launchApp({ id: 'steam', label: 'Steam' })
    expect(calls).toBe(1)
    answer({ ok: true, status: 200 })
    await first
  })

  // spec 10 R19
  it('a refused launch gives the interface back', async () => {
    render(<LaunchCurtain />)
    let done: Promise<void> = Promise.resolve()
    act(() => { done = launchApp({ id: 'steam', label: 'Steam' }) })
    await act(async () => { answer({ ok: false, status: 409 }); await done })
    expect(isPlaying()).toBe(false)
    expect(screen.queryByTestId('launch-curtain')).toBeNull()
  })

})

describe('a game launch', () => {
  it('leaves the ceremony alone, then is black at once: the library must not show again', async () => {
    const fill = vi.fn()
    vi.stubGlobal('gamecore', { coverFill: fill })
    render(<LaunchCurtain />)
    let done: Promise<void> = Promise.resolve()
    act(() => { done = launchGame({ systemId: 'dolphin', path: '/r/Zelda.iso', gameKey: 'Zelda.iso' }) })
    await act(async () => {})
    expect(calls).toBe(1)
    act(() => useStore.getState().setSession('Zelda.iso', 'dolphin'))     // game:started
    expect(screen.queryByTestId('launch-curtain')).toBeNull()
    expect(fill).not.toHaveBeenCalled()
    await act(async () => { answer({ ok: true, status: 200 }); await done })
    expect(screen.getByTestId('launch-curtain').style.animation).toBe('')
    expect(fill).toHaveBeenCalledTimes(1)     // the emulator comes up over this curtain
  })

  it('from elsewhere gets a plain black curtain', () => {
    useStore.setState({ sessionGameKey: 'Zelda.iso', sessionSystemId: 'dolphin', awaitingWindow: '' })
    render(<LaunchCurtain />)
    expect(screen.getByTestId('launch-curtain')).toBeTruthy()
    expect(screen.queryByText(/Starting/)).toBeNull()
  })
})
