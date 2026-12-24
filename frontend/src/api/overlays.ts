import { get, put } from './http'

/** A bezel that exists on this box and may therefore be offered. */
export interface OverlayOption {
  /** The filename, and what `choose()` takes back. */
  id: string
  label: string
  /** `console` exists only for a pack that runs several: mgba, dolphin. */
  level: 'game' | 'console' | 'system'
  asset: string
  /** The console id, on a `console` row only. */
  console?: string
}

export interface ResolvedOverlay {
  system_id: string
  /** 'game' | 'console' | 'system' | 'chosen' | 'declared' | 'off' | 'none'. `off` is
   *  the player's choice, `none` means no artwork was found. */
  source: string
  asset: string | null
  hole: { x: number; y: number; w: number; h: number } | null
  frame: { w: number; h: number } | null
  /** Which console of a pack that runs several, `null` for the others. */
  console?: string | null
}

export interface OverlayChoices {
  system_id: string
  rom: string | null
  /** null = automatic. Not the same as 'off'. */
  current: string | null
  resolved: ResolvedOverlay
  options: OverlayOption[]
}

/** The bezel around a game: which one it gets, and the player's choice. */
export const overlays = {
  choices: (systemId: string, rom: string) =>
    get<OverlayChoices>(`/overlays/choices/${encodeURIComponent(systemId)}?rom=${encodeURIComponent(rom)}`),
  /** `null` forgets the choice: a pack installed later then changes the answer. */
  choose: (systemId: string, rom: string, choice: string | null) =>
    put<{ ok: boolean; current: string | null; resolved: ResolvedOverlay }>(
      `/overlays/choices/${encodeURIComponent(systemId)}`, { rom, choice }),
}
