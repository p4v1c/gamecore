import { afterEach, expect, it, vi } from 'vitest'
import { api } from '.'

afterEach(() => vi.unstubAllGlobals())

it('gives the sentence of the server when a game is refused, not its number', async () => {
  const sentence = 'Zelda is not there any more. If it is on a USB disk, plug the disk in again.'
  vi.stubGlobal('fetch', async () => Response.json({ detail: sentence }, { status: 404 }))
  await expect(api.games.launch('nes', '/roms/zelda.nes')).rejects.toThrow(sentence)
})
