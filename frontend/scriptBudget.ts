import type { Plugin, Rollup } from 'vite'

/** What each page may load before anything is asked of it: a box starts from a slow disk. */
const KILOBYTES = { index: 300, cover: 10, overlay: 10 }

/** Refuses a build whose first scripts have grown. What a screen needs only when it opens goes in `components/later.tsx`. */
export const scriptBudget = (): Plugin => ({
  name: 'script-budget',
  generateBundle(_options, bundle) {
    const sizeWithImports = (file: string, seen = new Set<string>()): number => {
      const chunk = bundle[file] as Rollup.OutputChunk | undefined
      if (!chunk || chunk.type !== 'chunk' || seen.has(file)) return 0
      seen.add(file)
      return chunk.imports.reduce((sum, name) => sum + sizeWithImports(name, seen), chunk.code.length)
    }
    for (const [page, limit] of Object.entries(KILOBYTES)) {
      const entry = Object.values(bundle).find((file) => file.type === 'chunk' && file.isEntry && file.name === page)
      if (!entry) { this.error(`the page ${page} has no script`); continue }
      const kilobytes = sizeWithImports(entry.fileName) / 1000
      if (kilobytes > limit) this.error(`the first script of ${page} is ${kilobytes.toFixed(0)} KB, ${limit} at most`)
    }
  },
})
