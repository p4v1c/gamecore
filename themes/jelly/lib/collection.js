import {isApp, titleFromKey} from './catalog.js'

/** Every game on the box with its playtime, loaded once for Play, Collection
 * and search. When the list fails the views offer a retry. */
export function createCollection(sdk) {
  const {useState, useEffect} = sdk.ui
  let state = {status: 'idle', games: []}
  let systems = []
  let token = 0
  const listeners = new Set()
  const publish = (next) => { state = next; listeners.forEach((fn) => fn(state)) }

  async function load(next = systems) {
    systems = next || []
    const mine = ++token
    const machines = systems.filter((s) => !isApp(s))
    publish({...state, status: state.games.length ? 'refreshing' : 'loading'})
    const byId = new Map(machines.map((system) => [system.id, system]))
    const [played, listed] = await Promise.all([
      sdk.api.playtime.all().catch(() => []),
      machines.length ? sdk.api.games.all().catch(() => null) : [],
    ])
    if (mine !== token) return
    const history = new Map((Array.isArray(played) ? played : [])
      .map((p) => [`${p.system_id}:${p.game_key}`, p]))
    const games = (listed || []).filter((g) => g?.filename && byId.has(g.system_id)).map((g) => {
      const system = byId.get(g.system_id)
      const key = `${system.id}:${g.filename}`
      const p = history.get(key)
      return {
        kind: 'game', key, systemId: system.id, system, gameKey: g.filename, path: g.path,
        title: g.display_name || titleFromKey(sdk, g.filename), ext: g.ext,
        seconds: p?.total_secs || 0, lastPlayed: p?.last_played || null,
      }
    }).sort((a, b) => a.title.localeCompare(b.title, 'fr', {sensitivity: 'base'}))
    publish({status: listed ? 'ready' : 'error', games})
  }

  // Playtime moves after every session, and an emulator install adds a console.
  const refresh = () => { if (systems.length) load(systems) }
  sdk.system.onWsEvent('game:finished', refresh)
  sdk.system.onWsEvent('catalog:done', refresh)
  sdk.system.onWsEvent('playtime:rekeyed', refresh)

  /** The shared list; `systems` is what the host already fetched for Home. */
  function useCollection(next) {
    const [snap, setSnap] = useState(state)
    useEffect(() => {
      listeners.add(setSnap)
      setSnap(state)
      return () => listeners.delete(setSnap)
    }, [])
    useEffect(() => {
      if (next && next !== systems) load(next)
    }, [next])
    return snap
  }

  return {useCollection, retry: refresh, get: () => state}
}

/** Most recently played first, then the rest by title. */
export const byRecent = (games) => [...games].sort((a, b) =>
  String(b.lastPlayed || '').localeCompare(String(a.lastPlayed || '')))

/** Lower-case, accents gone, so "pokemon" finds "Pokémon". */
export const fold = (s) => String(s || '').normalize('NFD')
  .replace(/[̀-ͯ]/g, '').toLowerCase()
