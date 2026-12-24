/**
 * `sdk.ui.motion` and `sdk.ui.AnimatePresence`, part of the SDK since version 1.
 * The host does not use them and they weigh 100 KB, so they are loaded for the
 * first theme that reads them: the read throws the promise of the library. The
 * theme loader waits for it and builds the theme again; in a component,
 * Suspense does (ThemeProvider).
 */
type Framer = Pick<typeof import('framer-motion'), 'motion' | 'AnimatePresence'>

let loaded: Framer | undefined
let failure: unknown

export function framer(): Framer {
  if (failure) throw failure
  if (!loaded) throw load()
  return loaded
}

async function load(): Promise<void> {
  try {
    const { motion, AnimatePresence } = await import('framer-motion')
    loaded = { motion, AnimatePresence }
  } catch (error) {
    failure = error
  }
}
