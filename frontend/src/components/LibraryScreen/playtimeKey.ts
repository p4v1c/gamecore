import type { GameEntry } from '../../api'

/** A game in the `playtime` of the library: by its console too when the list has the games of all of them. */
export const playtimeKey = (game: GameEntry) =>
  game.system_id ? `${game.system_id}:${game.filename}` : game.filename
