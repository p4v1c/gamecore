/** What a theme says of a console or an application follows the system of the box. */
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { buildSdk } from '../lib/themeSdk'

const THEMES = '../../../themes'
beforeEach(() => { vi.resetModules() })
afterEach(() => { vi.unstubAllGlobals() })

/** The sentence for the PC once the theme is built on that system. */
async function pc(theme: string, platform: string): Promise<string> {
  vi.stubGlobal('fetch', vi.fn(async () => ({ ok: true, status: 200, json: async () => ({}) })))
  const sdk = buildSdk(theme, { selectTheme: vi.fn(async () => {}) })
  sdk.system.platform = platform
  const { default: create } = await import(/* @vite-ignore */ `${THEMES}/${theme}/index.js`)
  create(sdk)
  const file = theme === 'shelf' ? 'consoles' : 'catalog'
  const texts = await import(/* @vite-ignore */ `${THEMES}/${theme}/lib/${file}.js`)
  const app = { id: 'lutris', kind: 'console' }
  return JSON.stringify((texts.describe ?? texts.meta)(app))
}

it.each(['orbit', 'shelf'])('%s names the PC games of this system', async (theme) => {
  expect(await pc(theme, 'linux')).toContain('Lutris')
  vi.resetModules()
  expect(await pc(theme, 'windows')).not.toContain('through Lutris')
})
