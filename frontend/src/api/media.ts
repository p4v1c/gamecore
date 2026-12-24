import type { GameMediaIndex } from './index'
import { BASE, get } from './http'

/** The artworks of a game: `list()` says what exists, `url()` is the address of one. */
export const media = {
  list: (systemId: string, filename: string) =>
    get<GameMediaIndex>(`/media/${encodeURIComponent(systemId)}/${encodeURIComponent(filename)}`),
  url: (systemId: string, filename: string, type: string) =>
    `${BASE}/media/${encodeURIComponent(systemId)}/${encodeURIComponent(filename)}/media/${encodeURIComponent(type)}`,
}
