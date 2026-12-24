// SDL reads the pads. On Linux the packages of the system bring it; Windows has none, so ours carries the
// libraries of its authors, beside the program that opens them.
import { createHash } from 'node:crypto'

const RELEASES = 'https://github.com/libsdl-org/SDL/releases/download'
const LIMIT_MS = 60_000

/** To change a version: its address, and the SHA-256 of what is there. */
export const SDL = [
  { file: 'SDL2.dll', url: `${RELEASES}/release-2.32.10/SDL2-2.32.10-win32-x64.zip`,
    sha256: '6cf9706eefd0a4a06dc764007934d428afaf029fabdd408a9e646048c91e18fb' },
  { file: 'SDL3.dll', url: `${RELEASES}/release-3.4.0/SDL3-3.4.0-win32-x64.zip`,
    sha256: 'fdb00563e2a17e7125681da0e8b06afcc7e0ef7ab73b7edcd8f2f7bd0ae73d3e' },
]

/** What is at `url`, only when it is what was looked at when its sum was written here. */
export async function download({ url, sha256 }) {
  const answer = await fetch(url, { signal: AbortSignal.timeout(LIMIT_MS) })
  if (!answer.ok) throw new Error(`${url} answers ${answer.status}`)
  const bytes = Buffer.from(await answer.arrayBuffer())
  const found = createHash('sha256').update(bytes).digest('hex')
  if (found !== sha256) throw new Error(`${url} is another file than the one expected: ${found}`)
  return bytes
}
