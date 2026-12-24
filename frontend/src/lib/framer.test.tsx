import { cleanup, render, screen } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'
import { ThemeProvider } from '../components/ThemeSurface'
import { buildSdk } from './themeSdk'

afterEach(cleanup)

const sdk = () => buildSdk('some-theme', { selectTheme: vi.fn(async () => {}) })

// The two in one test: the library stays loaded after the first.
it('loads the animation library for the theme that reads it, and only then', async () => {
  const { ui } = sdk()                              // building the SDK asks for nothing
  let thrown: unknown
  try { ui.motion } catch (promise) { thrown = promise }
  expect(thrown).toBeInstanceOf(Promise)

  const Themed = () => {
    const { motion } = ui as { motion: { p: React.ComponentType<{ children: string }> } }
    return <motion.p>drawn</motion.p>
  }
  render(<ThemeProvider value={null as never}><Themed /></ThemeProvider>)
  expect(await screen.findByText('drawn')).toBeTruthy()
  expect(sdk().ui.AnimatePresence).toBeTruthy()
})
