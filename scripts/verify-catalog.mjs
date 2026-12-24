// Is everything the packs install still upstream? Asks the network, so it runs once a week and stops no release:
// .github/workflows/verify-catalog.yml. One line for each download, exit code 1 when one is gone.
import { existsSync, readFileSync, readdirSync } from 'node:fs'
import { fileURLToPath } from 'node:url'

const LIMIT_MS = 30_000
const CORES = 'https://buildbot.libretro.com/nightly/windows/x86_64/latest/'
const PADS = 'https://raw.githubusercontent.com/mdqinc/SDL_GameControllerDB/master/gamecontrollerdb.txt'
/** Programs every PC gets, at an address with its version. */
const PINNED_IN = ['backend/src/emulators/builds.rs', 'backend/src/emulators/programs.rs']

async function ask(url, options = {}) {
  const isApi = url.startsWith('https://api.github.com/')
  const headers = { ...options.headers, ...(isApi && process.env.GH_TOKEN && { authorization: `Bearer ${process.env.GH_TOKEN}` }) }
  const answer = await fetch(url, { ...options, headers, signal: AbortSignal.timeout(LIMIT_MS) })
  if (!answer.ok) throw new Error(`${url} answers ${answer.status}`)
  return answer
}

/** Only the first byte is asked for: some of these files are 200 MB. */
const isServed = async (url) => (await ask(url, { headers: { range: 'bytes=0-0' } })).body?.cancel()

/** `*` and `?`, as in the packs. */
export const matches = (pattern, name) =>
  new RegExp(`^${pattern.replace(/[.+^${}()|[\]\\]/g, '\\$&').replaceAll('*', '.*').replaceAll('?', '.')}$`, 'i').test(name)

async function flatpak({ appIds }) {
  const gone = []
  for (const id of appIds) {
    try {
      await ask(`https://flathub.org/api/v2/appstream/${id}`)
      // A renamed application keeps its page, and is installed under its new name.
      const renamed = await (await ask(`https://flathub.org/api/v2/eol/rebase/${id}`)).json()
      if (!renamed) continue
      gone.push(`${id} is now ${renamed}`)
    } catch (error) {
      gone.push(error.message)
    }
  }
  // One left of two still installs, and is a week of warning.
  if (gone.length) throw new Error(gone.join('; '))
}

async function pacman({ packages }) {
  for (const name of packages) {
    const { results } = await (await ask(`https://archlinux.org/packages/search/json/?name=${encodeURIComponent(name)}`)).json()
    if (!results?.length) throw new Error(`Arch Linux has no package ${name}`)
  }
}

async function github({ repo, asset, assetPattern, version = 'latest' }) {
  const wanted = assetPattern ?? asset
  const which = version === 'latest' ? 'latest' : `tags/${encodeURIComponent(version)}`
  const { tag_name: tag, assets } = await (await ask(`https://api.github.com/repos/${repo}/releases/${which}`)).json()
  const found = assets.filter(({ name }) => matches(wanted, name))
  if (found.length !== 1) throw new Error(`release ${tag} of ${repo} has ${found.length} files matching ${wanted}`)
  await isServed(found[0].browser_download_url)
}

async function retroarch({ core }) {
  const index = await (await ask(`${CORES}.index-extended`)).text()
  const name = `${core}_libretro.dll.zip`
  if (!index.split('\n').some((line) => line.trim().split(/\s+/)[2] === name)) throw new Error(`libretro has no ${name}`)
}

const PROVIDERS = { flatpak, pacman, github, 'github-asset': github, 'github-archive': github, retroarch, url: ({ url }) => isServed(url) }

/** Each `install` block of the packs in `folder`. */
export function installs(folder) {
  return readdirSync(folder, { withFileTypes: true })
    .filter((entry) => entry.isDirectory() && existsSync(`${folder}/${entry.name}/pack.json`))
    .flatMap(({ name }) => {
      const pack = JSON.parse(readFileSync(`${folder}/${name}/pack.json`, 'utf8'))
      return ['linux', 'windows'].filter((system) => pack[system]?.install)
        .map((system) => ({ who: `${name}, ${system}`, install: pack[system].install }))
    })
}

/** The addresses of programs and archives in a Rust source, those written on several lines too. */
export const pinned = (source) =>
  [...source.replace(/\\\n\s*/g, '').matchAll(/"(https:\/\/[^"{}]+\.(?:7z|exe|zip))"/g)].map(([, url]) => url)

async function main() {
  const tasks = installs('catalog').map(({ who, install }) => [who, () => {
    const provider = PROVIDERS[install.provider]
    if (!provider) throw new Error(`scripts/verify-catalog.mjs does not know the provider ${install.provider}`)
    return provider(install)
  }])
  for (const file of PINNED_IN) {
    tasks.push([file, async () => {
      const urls = pinned(readFileSync(file, 'utf8'))
      if (!urls.length) throw new Error('no address found in it any more')
      for (const url of urls) await isServed(url)
    }])
  }
  tasks.push(['controller names', () => isServed(PADS)])

  let gone = 0
  for (const [who, look] of tasks) {
    try {
      await look()
      console.log(`OK    ${who}`)
    } catch (error) {
      gone++
      console.log(`GONE  ${who}: ${error.message}`)
    }
  }
  console.log(`${tasks.length - gone} of ${tasks.length} found`)
  process.exitCode = gone ? 1 : 0
}

if (process.argv[1] === fileURLToPath(import.meta.url)) main()
