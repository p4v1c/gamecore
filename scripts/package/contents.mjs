// What a release is made of: which files of the repository, and where each goes.
import { SDL } from './sdl.mjs'

/** `{linux, windows}`: the folder of `install/` that the other system does not want. */
const OTHER_INSTALL = { linux: 'install/windows/', windows: 'install/linux/' }
const COPIED = ['backend/data/', 'catalog/', 'install/', 'themes/']
/** Electron runs what is in this folder of its own. */
const SHELL_CODE = 'shell/resources/app/'
/** The code of a pack is in the program. */
const NOT_SHIPPED = /(^|\/)(tests?|node_modules)\/|(^|\/)(\.gitattributes|package-lock\.json)$|^catalog\/.*\.rs$/

/** Where a tracked file goes in the release. `null`: it stays here. */
export function placeOf(path, system) {
  if (NOT_SHIPPED.test(path) || path.startsWith(OTHER_INSTALL[system])) return null
  if (path === 'LICENSE' || COPIED.some((folder) => path.startsWith(folder))) return path
  return path.startsWith('electron/') ? SHELL_CODE + path.slice('electron/'.length) : null
}

const suffix = (system) => (system === 'windows' ? '.exe' : '')

/** The programs cargo builds, by the package that holds them. */
export const programs = (system) => ({
  backend: ['gamecore'],
  setup: ['gamecore-setup', 'gamecore-session'],
  // Root's part, on Linux only.
  ...(system === 'linux' && { helper: ['gamecore-helper'] }),
})

export const programFiles = (system) => Object.values(programs(system)).flat().map((name) => name + suffix(system))
export const shellProgram = (system) => `shell/GameCore${suffix(system)}`

/** Without one of these an installed PC refuses the release: `check` in setup/src/release.rs. Without SDL it
 *  takes it, and hears no pad. */
export const needed = (system) => [
  'VERSION', 'release.json', 'frontend/dist/index.html', shellProgram(system),
  ...programFiles(system).map((name) => `bin/${name}`),
  ...(system === 'windows' ? SDL.map(({ file }) => `bin/${file}`) : []),
]

/** What only a build for the trials holds. Players must never get one. */
export const TRIAL_WORDS = ['GAMECORE_FAKE', '/api/dev/', 'gamecore-development-key-public!']
