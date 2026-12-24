/** What a theme says of a console or an application follows the system of the box. */
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { buildSdk } from '../lib/themeSdk'

const THEMES = '../../../themes'
beforeEach(() => { vi.resetModules() })
afterEach(() => { vi.unstubAllGlobals() })

/** The sentence for Twitch once the theme is built on that system. */
async function twitch(theme: string, platform: string): Promise<string> {
  vi.stubGlobal('fetch', vi.fn(async () => ({ ok: true, status: 200, json: async () => ({}) })))
  const sdk = buildSdk(theme, { selectTheme: vi.fn(async () => {}) })
  sdk.system.platform = platform
  const { default: create } = await import(/* @vite-ignore */ `${THEMES}/${theme}/index.js`)
  create(sdk)
  const file = theme === 'shelf' ? 'consoles' : 'catalog'
  const texts = await import(/* @vite-ignore */ `${THEMES}/${theme}/lib/${file}.js`)
  const app = { id: 'twitch', kind: 'app' }
  return JSON.stringify((texts.appStyle ?? texts.describe)(app))
}

it.each(['jelly', 'orbit', 'shelf'])('%s names the Twitch of this system', async (theme) => {
  expect(await twitch(theme, 'linux')).toContain('EmberTV')
  vi.resetModules()
  expect(await twitch(theme, 'windows')).not.toContain('EmberTV')
})
