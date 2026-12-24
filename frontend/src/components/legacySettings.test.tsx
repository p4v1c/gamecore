/** The settings names of older SDKs: a theme with a menu of its own still opens every page. */
import { act, cleanup, render, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import * as defaults from './defaults'

beforeEach(() => {
  Element.prototype.scrollIntoView = () => {}
  // spec 10 R60
  vi.stubGlobal('fetch', vi.fn(async () => { throw new Error('nothing answers') }))
})
afterEach(() => { cleanup(); vi.unstubAllGlobals() })

const TITLES: Record<string, string> = {
  wifi: 'Wi-Fi', audio: 'Audio', bluetooth: 'Bluetooth', standby: 'System', themes: 'Themes',
  update: 'System', catalog: 'Emulators & apps', bios: 'BIOS', storage: 'System',
}

it('keeps the names', () => {
  expect(defaults.SETTINGS_PAGE_IDS.sort()).toEqual([...Object.keys(TITLES), 'desktop'].sort())
})

it.each(Object.entries(TITLES))('opens %s on its page, even with nothing answering', async (id, title) => {
  const Page = defaults.DefaultSettingsPages[id as 'wifi']
  const { container } = render(<Page onClose={() => {}} />)
  await waitFor(() => expect(container.querySelector('.gcs-set-main')).toBeTruthy())
  expect(container.querySelector('.gcs-set-row[aria-current]')?.textContent).toContain(title)
})

it('goes back to the menu of the theme', async () => {
  const onBack = vi.fn(), onClose = vi.fn()
  const { container } = render(<defaults.DefaultSettingsPages.wifi onClose={onClose} onBack={onBack} />)
  await waitFor(() => expect(container.querySelector('.gcs-set-main')).toBeTruthy())
  act(() => { window.dispatchEvent(new CustomEvent('gp:back')) })
  expect(onBack).toHaveBeenCalledTimes(1)
  expect(onClose).not.toHaveBeenCalled()
})
