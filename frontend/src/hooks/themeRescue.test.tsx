/** L1 + R1 held for two seconds: the way out of a theme that draws nothing. */
import { act, cleanup, renderHook } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { useStore } from '../store'
import { getSafeMode } from '../lib/themeSafety'
import { useTheme } from './useTheme'

let frame: (pad: unknown) => void = () => {}
vi.mock('./useGamepad', () => ({
  GP_BTN: { L1: 4, R1: 5 },
  onGamepadFrame: (act: typeof frame) => { frame = act; return () => {} },
}))
vi.mock('./useWebSocket', () => ({ onWsEvent: () => () => {} }))
const Shell = () => null
vi.mock('../lib/themeLoader', async original => ({
  ...await original<object>(),
  fetchThemeIndex: async () => ({ sdk_version: 12, active: 'orbit', themes: [{ id: 'orbit', compatible: true }] }),
  loadTheme: async () => ({ shell: Shell, splash: Shell }),
  setActiveTheme: (id: string | null) => chosen(id),
}))
const chosen = vi.fn(async (_id: string | null) => {})

const held = (...buttons: number[]) =>
  ({ buttons: Array.from({ length: 17 }, (_, i) => ({ pressed: buttons.includes(i) })) })
let now = 0
const at = (ms: number, pad: unknown) => act(() => { now = ms; frame(pad) })

beforeEach(() => {
  localStorage.clear()
  chosen.mockClear()
  vi.spyOn(performance, 'now').mockImplementation(() => now)
  vi.spyOn(console, 'warn').mockImplementation(() => {})
  useStore.setState({ sessionGameKey: null })
})
afterEach(() => { cleanup(); vi.restoreAllMocks(); useStore.setState({ sessionGameKey: null }) })

async function themed() {
  const { result } = renderHook(() => useTheme())
  await act(async () => { await new Promise(done => setTimeout(done, 0)) })
  expect(result.current.themeId).toBe('orbit')
  return result
}

// spec 10 R43
it('goes back to the default look after two seconds, not before', async () => {
  const theme = await themed()
  at(1000, held(4, 5))
  at(2900, held(4, 5))
  expect(theme.current.themeId).toBe('orbit')
  at(3000, held(4, 5))
  expect(theme.current.themeId).toBeNull()
  expect(theme.current.shell).toBeUndefined()
  expect(chosen).toHaveBeenCalledWith(null)
  expect(getSafeMode()?.themeId).toBe('orbit')
})

// spec 10 R43
it('starts again when one button is let go, and never counts during a game', async () => {
  const theme = await themed()
  at(1000, held(4, 5))
  at(2000, held(4))
  at(2500, held(4, 5))
  at(4000, held(4, 5))
  expect(theme.current.themeId).toBe('orbit')
  act(() => useStore.setState({ sessionGameKey: 'game.iso', sessionSystemId: 'ps2' }))
  at(9000, held(4, 5))
  expect(theme.current.themeId).toBe('orbit')
  expect(chosen).not.toHaveBeenCalled()
})
