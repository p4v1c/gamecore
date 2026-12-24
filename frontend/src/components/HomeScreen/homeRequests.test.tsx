/** What the home screen asks of the server: one list for the grid and its counts, whatever the number of consoles. */
import { act, cleanup, render } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import HomeScreen from './index'
import LibraryScreen from '../LibraryScreen'
import TopBar from '../TopBar'
import type { HomeViewProps } from './types'
import type { LibraryViewProps } from '../LibraryScreen/types'
import { useStore } from '../../store'

const emit: Record<string, (data: Record<string, unknown>) => void> = {}
vi.mock('../../hooks/useWebSocket', async original => ({
  ...await original<object>(),
  onWsEvent: (event: string, act: (data: Record<string, unknown>) => void) => {
    emit[event] = act
    return () => {}
  },
}))

/** Budget of the first home screen. */
const MOST_REQUESTS = 6
const consoles = Array.from({ length: 30 }, (_, i) => ({ id: `c${i}`, kind: 'emulator', label: `C${i}`, gameCount: i }))
let grid: object[]
let asked: string[]

beforeEach(() => {
  asked = []
  grid = [...consoles, { id: 'youtube', kind: 'app', label: 'YouTube' }]
  vi.stubGlobal('fetch', vi.fn(async (address: string) => {
    asked.push(address)
    const body = address.endsWith('/systems') ? grid
      : address.endsWith('/sysinfo') ? { controllers: [] }
        : address.endsWith('/games?systems=all') ? [
          { system_id: 'c1', filename: 'Same.rom', display_name: 'Same', path: '/1' },
          { system_id: 'c2', filename: 'Same.rom', display_name: 'Same', path: '/2' }] : []
    return { ok: true, status: 200, json: async () => body }
  }))
  useStore.setState({ screen: 'home', gridFocusIdx: 0, gridPage: 0, selectedSystemId: null })
})
afterEach(() => { cleanup(); vi.unstubAllGlobals() })

const flush = () => act(async () => { await new Promise(done => setTimeout(done, 0)) })
let seen: HomeViewProps
const View = (props: HomeViewProps) => { seen = props; return null }

it('counts the games of thirty consoles within its budget', async () => {
  render(<><TopBar onSettings={() => {}} onPower={() => {}} /><HomeScreen onLaunchApp={() => {}} view={View} /></>)
  await flush()
  expect(seen.counts.c7).toBe(7)
  expect(seen.counts.youtube).toBeUndefined()
  expect(seen.totals.games).toBe(435)
  expect(asked.length).toBeLessThanOrEqual(MOST_REQUESTS)
  expect(asked.filter(address => address.includes('/games'))).toEqual([])
})

it('counts one more when a game arrives', async () => {
  render(<HomeScreen onLaunchApp={() => {}} view={View} />)
  await flush()
  grid = [{ ...consoles[0], gameCount: 1 }]
  act(() => emit.rom_uploaded({ system_id: 'c0' }))
  await flush()
  expect(seen.counts.c0).toBe(1)
})

it('opens the library of every console with one list of games', async () => {
  let library!: LibraryViewProps
  useStore.setState({ screen: 'library', selectedSystemId: '__all__' })
  render(<LibraryScreen view={props => { library = props; return null }} />)
  await flush()
  // spec 10 R34
  expect(library.games.map(game => game.system_id)).toEqual(['c1', 'c2'])
  expect(asked.filter(address => address.includes('/games'))).toEqual(['/api/games?systems=all'])
})

it('asks again each time it is back on the screen, for what was deleted meanwhile', async () => {
  useStore.setState({ modalDepth: 0, gridFocusIdx: 2 })
  render(<HomeScreen onLaunchApp={() => {}} view={View} />)
  await flush()
  act(() => useStore.setState({ screen: 'library' }))
  grid = consoles.slice(1)
  act(() => useStore.setState({ screen: 'home' }))
  await flush()
  expect(seen.counts.c0).toBeUndefined()
  expect(seen.systems[seen.focusIdx].id).toBe('c2')
  expect(asked.filter(address => address.endsWith('/systems'))).toHaveLength(2)
})

it('reads the hours of a library again once a game has ended', async () => {
  useStore.setState({ screen: 'library', selectedSystemId: 'c1' })
  render(<LibraryScreen view={() => null} />)
  await flush()
  const before = asked.filter(address => address.includes('playtime')).length
  act(() => emit['game:finished']({}))
  await flush()
  expect(asked.filter(address => address.includes('playtime'))).toHaveLength(before + 1)
})
