/**
 * Finding out whether a game is still running, rather than assuming it is.
 *
 * Same shape as the standby resynchronisation next door, and found by the same
 * reasoning: the front end learned the session from `game:started` and
 * `game:finished`, so it only ever knew what happened while it was listening.
 *
 * Lose the socket with a game up — Chromium reloading is enough, so is the
 * backend restarting — let the emulator quit during the outage, and reconnect.
 * The finish was broadcast to nobody. The store kept `sessionGameKey`, the
 * session guard kept blocking every press, and the only ways out were another
 * game or a reload.
 *
 * Two halves, because either alone still loses the case it does not cover:
 *
 *   · the backend announces the session on every connection, `{}` included —
 *     silence used to mean "no game", which is indistinguishable from a lost
 *     message;
 *   · the client asks over HTTP on open as well, and refuses to write its
 *     answer if an event has spoken since. A reply that describes the box a
 *     moment ago must not clear a game that started while it was in flight.
 */
import { render, act, cleanup } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { useSessionScreen } from './useSessionScreen'
import { useWebSocket, syncSession, launchSession } from './useWebSocket'
import { useStore } from '../store'
import { api } from '../api'

class FakeSocket {
  static instances: FakeSocket[] = []
  readyState = 1
  onopen: (() => void) | null = null
  onclose: (() => void) | null = null
  onerror: (() => void) | null = null
  onmessage: ((e: { data: string }) => void) | null = null
  constructor() { FakeSocket.instances.push(this) }
  close() { this.readyState = 3; this.onclose?.() }
}

const send = (socket: FakeSocket, event: string, data: Record<string, unknown> = {}) =>
  act(() => { socket.onmessage?.({ data: JSON.stringify({ event, data }) }) })

const Host = () => { useWebSocket(); return null }

// spec 10 R2
it('does not resurrect a game that finishes before its launch HTTP reply', async () => {
  vi.stubGlobal('WebSocket', FakeSocket)
  useStore.setState({ sessionGameKey: null, sessionSystemId: null })
  let resolve!: (value: any) => void
  vi.spyOn(api.games, 'launch').mockImplementation(() => new Promise(yes => { resolve = yes }))
  render(<Host />)
  const request = launchSession('gc', '/test/quick.iso', 'quick.iso')
  const socket = FakeSocket.instances[0]
  send(socket, 'game:started', { game_key: 'quick.iso', system_id: 'gc', session: 91 })
  send(socket, 'game:finished', { session: 91 })
  await act(async () => { resolve({ ok: true }); await request })
  expect(useStore.getState().sessionGameKey).toBeNull()
})

describe('what a launch tells the shell about the screen', () => {
  const Shell = () => { useWebSocket(); useSessionScreen(); return null }

  /** The claims made so far, the first one at the backend's word that nothing runs. */
  function shell(): { claims: boolean[]; socket: FakeSocket } {
    const claims: boolean[] = []
    vi.stubGlobal('WebSocket', FakeSocket)
    vi.stubGlobal('gamecore', { sessionScreen: (owned: boolean) => claims.push(owned) })
    useStore.setState({ sessionGameKey: null, sessionSystemId: null, awaitingWindow: null })
    render(<Shell />)
    send(FakeSocket.instances[0], 'game:running', {})
    return { claims, socket: FakeSocket.instances[0] }
  }
  const zelda = { game_key: 'Zelda.iso', system_id: 'dolphin', session: 7 }

  it('nothing before the window: a claim taken back closes the launch cover', () => {
    const { claims, socket } = shell()
    send(socket, 'game:started', zelda)
    expect(claims).toEqual([false])
    send(socket, 'game:presented', zelda)
    expect(claims).toEqual([false, true])
  })

  // spec 10 R14
  it('nothing at all for a game that ends without a window', () => {
    const { claims, socket } = shell()
    send(socket, 'game:started', zelda)
    send(socket, 'game:finished', zelda)
    expect(claims).toEqual([false])
  })

  it('nothing before the window either when the launch reply comes first', () => {
    const { claims, socket } = shell()
    act(() => useStore.getState().setSession('Zelda.iso', 'dolphin'))
    send(socket, 'game:started', zelda)
    expect(claims).toEqual([false])
  })

  it('nothing for a game suspended while it loads', () => {
    const { claims, socket } = shell()
    send(socket, 'game:started', zelda)
    send(socket, 'game:backgrounded', { state_snapshot: { background: [zelda] } })
    expect(claims).toEqual([false])
    send(socket, 'game:foregrounded', { state_snapshot: { ...zelda, background: [] } })
    expect(claims).toEqual([false, true])
  })

  // spec 10 R8
  it('and once the window is up a late reply does not ask for it again', () => {
    const { claims, socket } = shell()
    send(socket, 'game:started', zelda)
    send(socket, 'game:presented', zelda)
    act(() => useStore.getState().setSession('Zelda.iso', 'dolphin'))
    expect(claims).toEqual([false, true])
  })
})

afterEach(() => {
  cleanup()
  // The socket is module state, not component state: `connect()` reuses one
  // that still looks open, so the next test would never get an instance of its
  // own. Marked closed by assignment rather than `close()`, which would arm a
  // reconnection three seconds into whatever runs next.
  FakeSocket.instances.forEach(s => { s.onclose = null; s.readyState = 3 })
  vi.restoreAllMocks(); vi.unstubAllGlobals(); vi.useRealTimers()
  FakeSocket.instances = []
})

describe('a session that ended while nobody was connected', () => {
  it('is let go of when the socket comes back', async () => {
    vi.useFakeTimers()
    vi.stubGlobal('WebSocket', FakeSocket)
    vi.spyOn(api.standby, 'get').mockResolvedValue({ state: 'active' } as never)
    vi.spyOn(api.games, 'session').mockResolvedValue({})
    useStore.setState({ sessionGameKey: null, sessionSystemId: null })

    render(<Host />)
    await act(async () => { FakeSocket.instances[0].onopen?.() })
    await send(FakeSocket.instances[0], 'game:started', { game_key: 'old.rom', system_id: 'gc' })
    expect(useStore.getState().sessionGameKey).toBe('old.rom')

    act(() => FakeSocket.instances[0].close())
    // The emulator quits here. Nobody hears `game:finished`.
    await act(async () => { vi.advanceTimersByTime(3000) })
    await act(async () => { FakeSocket.instances[1].onopen?.() })
    expect(useStore.getState().sessionGameKey).toBeNull()
  })

  // spec 10 R1
  it('is let go of on the announcement alone, without the HTTP answer', async () => {
    vi.stubGlobal('WebSocket', FakeSocket)
    vi.spyOn(api.standby, 'get').mockRejectedValue(new Error('offline'))
    vi.spyOn(api.games, 'session').mockRejectedValue(new Error('offline'))
    useStore.setState({ sessionGameKey: 'old.rom', sessionSystemId: 'gc' })

    render(<Host />)
    await act(async () => { FakeSocket.instances[0].onopen?.() })
    // What `ws.connect()` sends when nothing is running.
    await send(FakeSocket.instances[0], 'game:running', {})
    expect(useStore.getState().sessionGameKey).toBeNull()
  })

  it('still restores a game that is genuinely running', async () => {
    vi.stubGlobal('WebSocket', FakeSocket)
    vi.spyOn(api.standby, 'get').mockRejectedValue(new Error('offline'))
    vi.spyOn(api.games, 'session').mockRejectedValue(new Error('offline'))
    useStore.setState({ sessionGameKey: null, sessionSystemId: null })

    render(<Host />)
    await act(async () => { FakeSocket.instances[0].onopen?.() })
    await send(FakeSocket.instances[0], 'game:running', { game_key: 'live.iso', system_id: 'ps2' })
    expect(useStore.getState().sessionGameKey).toBe('live.iso')
    expect(useStore.getState().sessionSystemId).toBe('ps2')
  })
})

describe('the HTTP answer and the events it may not overrule', () => {
  // spec 10 R3
  it('does not clear a game that started while it was in flight', async () => {
    vi.stubGlobal('WebSocket', FakeSocket)
    vi.spyOn(api.standby, 'get').mockRejectedValue(new Error('offline'))
    let answer!: (v: { game_key?: string }) => void
    vi.spyOn(api.games, 'session').mockReturnValue(new Promise(r => { answer = r }))
    useStore.setState({ sessionGameKey: null, sessionSystemId: null })

    render(<Host />)
    await act(async () => { FakeSocket.instances[0].onopen?.() })   // request sent, unanswered
    await send(FakeSocket.instances[0], 'game:started', { game_key: 'new.rom', system_id: 'gc' })
    await act(async () => { answer({}); await Promise.resolve() })
    expect(useStore.getState().sessionGameKey).toBe('new.rom')
  })

  // spec 10 R4
  it('says nothing rather than something wrong when the box does not answer', async () => {
    vi.spyOn(api.games, 'session').mockRejectedValue(new Error('offline'))
    useStore.setState({ sessionGameKey: 'live.iso', sessionSystemId: 'ps2' })
    await syncSession()
    expect(useStore.getState().sessionGameKey).toBe('live.iso')
  })
})
