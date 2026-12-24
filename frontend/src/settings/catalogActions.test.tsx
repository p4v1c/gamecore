/**
 * Settings → Emulators & apps, with a pad in hand: what ✕ does on each row, and
 * what the player reads while it runs and when it fails.
 *
 * Both pages: the one every theme shares, and the overlay a theme can still
 * open from its own list. No box is touched: `calls` is what would have run.
 */
import { act, cleanup, render, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { createElement } from 'react'
import { CatalogPage } from '../components/modals/settings/CatalogPage'
import { buildSdk } from '../lib/themeSdk'
import { createCatalogPage } from '../settings/catalog'

const listeners = vi.hoisted(() => new Map<string, Set<(data: unknown) => void>>())
vi.mock('../hooks/useWebSocket', () => ({
  onWsEvent: (name: string, fn: (d: unknown) => void) => {
    if (!listeners.has(name)) listeners.set(name, new Set())
    listeners.get(name)!.add(fn)
    return () => listeners.get(name)?.delete(fn)
  },
}))
const emit = (name: string, data: unknown) => act(async () => { listeners.get(name)?.forEach(fn => fn(data)) })
const press = async (...names: string[]) => {
  for (const name of names) await act(async () => { window.dispatchEvent(new CustomEvent(`gp:${name}`)) })
}

const row = (id: string, label: string, rest: object) => ({
  id, label, kind: 'emulator', family: 'Sony', platform: id, color: '#123456', emulatorName: `${id}-emu`,
  description: '', origin: 'shipped', restricted: [], logo: null, installed: false, present: false, version: '', ...rest,
})
const PACKS = [
  row('ps1', 'PlayStation', { installed: true, present: true, version: '1.2' }),
  row('ps2', 'PlayStation 2', { installed: true, present: false }),
  row('psp', 'PSP', { present: true }),
  row('steam', 'Steam', { kind: 'app', family: '', installed: true, present: null }),
]
let calls: string[]

beforeEach(() => {
  calls = []
  Element.prototype.scrollIntoView = () => {}       // jsdom lays nothing out
  vi.stubGlobal('fetch', vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const path = String(input).split('/api/catalog')[1]
    if (init?.method === 'POST') calls.push(path)
    return { ok: true, status: 200, statusText: 'OK', json: async () => (path === '' ? PACKS : {}) }
  }))
})
afterEach(() => { cleanup(); listeners.clear(); vi.unstubAllGlobals() })

/** The shared page, on the first system of its first group. */
async function shared() {
  const Page = createCatalogPage(buildSdk('shelf', { selectTheme: vi.fn(async () => {}) })) as
    React.ComponentType<{ active: boolean; onLeave: () => void }>
  const onLeave = vi.fn()
  const { container } = render(createElement(Page, { active: true, onLeave }))
  await waitFor(() => expect(container.querySelector('.gcs-grp')).toBeTruthy())
  await press('confirm', 'dpad-down')
  const rows = () => [...container.querySelectorAll('.gcs-pack')].map(r => r.textContent)
  return { container, rows, onLeave }
}

it('says what is here of each system, and keeps the applications apart', async () => {
  const { container, rows } = await shared()
  expect(rows()).toEqual(['PlayStationps1-emu 1.2Remove', 'PlayStation 2ps2-emu · its program is missingInstallRemove',
    'PSPpsp-emu · not on the home screenInstall'])
  expect([...container.querySelectorAll('.gcs-grp-name')].map(g => g.textContent)).toEqual(['Sony', 'Applications'])
})

it('removes on the second press only, and moving away in between disarms it', async () => {
  const { rows } = await shared()
  await press('confirm')
  expect(rows()[0]).toContain('Press again to remove')
  await press('dpad-down', 'dpad-up', 'confirm')
  expect(calls).toEqual([])
  await press('confirm')
  expect(calls).toEqual(['/ps1/remove'])
})

it('installs a tile again when its program is gone, and still lets it go', async () => {
  const { container, onLeave } = await shared()
  await press('dpad-down', 'confirm')
  expect(calls).toEqual(['/ps2/install'])
  await emit('catalog:done', { action: 'install', id: 'ps2', success: false, message: 'could not reach github.com' })
  expect(container.textContent).toContain('PlayStation 2: could not reach github.com')

  await press('dpad-right', 'confirm', 'dpad-left', 'dpad-right', 'confirm')     // ← is not the way out here
  expect(onLeave).not.toHaveBeenCalled()
  expect(calls).toHaveLength(1)
  await press('confirm')
  expect(calls).toEqual(['/ps2/install', '/ps2/remove'])
})

it('shows how far the command is', async () => {
  const { container } = await shared()
  await press('dpad-down', 'dpad-down', 'confirm')
  await emit('catalog:log', { line: '[gamecore-emu]   downloading ppsspp.zip: 40 % (10 of 24 MB)' })
  expect(container.textContent).toContain('Working: downloading ppsspp.zip: 40 % (10 of 24 MB)')
  await emit('catalog:done', { action: 'install', id: 'psp', success: true, message: '' })
  expect(container.textContent).not.toContain('Working')
})

it('does the same on the page a theme opens on its own', async () => {
  const { container } = render(<CatalogPage onClose={() => {}} onBack={() => {}} />)
  await waitFor(() => expect(container.textContent).toContain('Sony'))
  await press('confirm', 'dpad-down')                                  // installed first, then by name
  await press('confirm', 'dpad-down', 'x', 'dpad-up', 'dpad-down')     // both disarmed
  expect(calls).toEqual([])
  expect(container.textContent).toContain('Its program is missing')
  await press('confirm')
  await emit('catalog:done', { action: 'install', id: 'ps2', success: false, message: 'could not reach github.com' })
  expect(container.textContent).toContain('could not reach github.com')
  await press('x', 'x')
  expect(calls).toEqual(['/ps2/install', '/ps2/remove'])
})
