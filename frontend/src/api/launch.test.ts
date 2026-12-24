import { afterEach, expect, it, vi } from 'vitest'
import { api } from '.'

afterEach(() => vi.unstubAllGlobals())

it('gives the sentence of the server when a game is refused, not its number', async () => {
  const sentence = 'Zelda is not there any more. If it is on a USB disk, plug the disk in again.'
  vi.stubGlobal('fetch', async () => Response.json({ detail: sentence }, { status: 404 }))
  await expect(api.games.launch('nes', '/roms/zelda.nes')).rejects.toThrow(sentence)
})

it.each([
  ['get', () => api.update.check()],
  ['post', () => api.update.apply()],
])('gives the sentence of the server after a %s too', async (_, ask) => {
  vi.stubGlobal('fetch', async () => Response.json({ detail: 'GitHub has no release of GameCore yet.' }, { status: 503 }))
  await expect(ask()).rejects.toThrow('GitHub has no release of GameCore yet.')
})
