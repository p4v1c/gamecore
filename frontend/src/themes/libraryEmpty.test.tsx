/** An empty list says how a game gets in: at the web page's address, or as a console that takes no ROM needs it. */
import type { ComponentType } from 'react'
import { render, cleanup, act } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'
import LibraryScreen from '../components/LibraryScreen'
import DefaultLibraryView from '../components/LibraryScreen/DefaultLibraryView'
import type { LibraryViewProps } from '../components/LibraryScreen/types'
import { api, type SysInfo, type SystemEntry } from '../api'
import { forgetBox } from '../lib/box'
import { buildSdk } from '../lib/themeSdk'
import { useStore } from '../store'

type View = ComponentType<LibraryViewProps>

/** The library view a theme hands to the host's Shell. */
async function viewOf(theme: string): Promise<View> {
  if (theme === 'default') return DefaultLibraryView
  const path = `../../../themes/${theme}/index.js`
  const { default: create } = await import(/* @vite-ignore */ path)
  const sdk = buildSdk(theme, { selectTheme: async () => {} })
  let view: View | undefined
  const Shell = (p: { libraryView?: View }) => { view = p.libraryView; return null }
  const Theme = create({ ...sdk, defaults: { ...sdk.defaults, Shell } }).shell
  render(<Theme />)
  cleanup()
  return view!
}

afterEach(() => { cleanup(); vi.restoreAllMocks() })

// spec 10 R33
it.each(['default', 'jelly', 'orbit', 'shelf', 'summer'].flatMap(theme =>
  [[theme, 'windows', 'GameCore - Games to allow'], [theme, 'linux', 'making its .sh file executable']] as const))('%s on %s says how a ROM, a recompiled game and a PC game get in', async (theme, platform, allowed) => {
  vi.spyOn(api.systems, 'get').mockImplementation(async id =>
    ({ id, kind: 'emulator', label: id, portsOnly: id === 'switch2', extensions: id === 'lutris' ? ['*.url', '*.lnk'] : ['*.nes'] }))
  vi.spyOn(api.games, 'list').mockResolvedValue([])
  vi.spyOn(api.playtime, 'forSystem').mockResolvedValue([])
  forgetBox()
  // The library asks for the address each time, and the system once.
  vi.spyOn(api, 'sysinfo').mockResolvedValue({ web: 'https://tv.local:8443', platform } as SysInfo)
  const view = await viewOf(theme)
  useStore.setState({ screen: 'library', selectedSystemId: 'switch2' })
  const r = render(<LibraryScreen view={view} />)
  await act(async () => { await new Promise(done => setTimeout(done, 20)) })
  expect(r.container.textContent).toContain(allowed)

  act(() => useStore.setState({ selectedSystemId: 'lutris' }))
  await act(async () => { await new Promise(done => setTimeout(done, 20)) })
  expect(r.container.textContent).toContain('Install a game in Steam')

  act(() => useStore.setState({ selectedSystemId: 'nes' }))
  await act(async () => { await new Promise(done => setTimeout(done, 20)) })
  expect(r.container.textContent).toContain('https://tv.local:8443')
  expect(r.container.textContent).not.toMatch(/recompiled|Install a game in Steam/)
})

// spec 10 R33
it.each(['default', 'jelly', 'orbit', 'shelf', 'summer'])('%s counts one game as one game', async theme => {
  vi.spyOn(api.systems, 'get').mockResolvedValue({ id: 'nes', kind: 'emulator', label: 'NES' } as SystemEntry)
  vi.spyOn(api.games, 'list').mockResolvedValue([{ filename: 'Tetris.nes', display_name: 'Tetris', path: 'Tetris.nes', size: 1, ext: 'NES' }])
  vi.spyOn(api.playtime, 'forSystem').mockResolvedValue([])
  vi.spyOn(api, 'sysinfo').mockResolvedValue({} as SysInfo)
  const view = await viewOf(theme)
  useStore.setState({ screen: 'library', selectedSystemId: 'nes' })
  const r = render(<LibraryScreen view={view} />)
  await act(async () => { await new Promise(done => setTimeout(done, 20)) })
  expect(r.container.textContent).toMatch(/Tetris|1 game/)
  expect(r.container.textContent).not.toMatch(/\b1 games/)
})
