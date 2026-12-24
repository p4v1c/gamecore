import { get, postDetailed } from './http'

/** `resumes` grows by one per wake; see backend/src/power/sleep.rs. */
export interface PowerState {
  resting: boolean
  resumes: number
  /** From the sleep announcement until the TV is back; older backends omit it. */
  sleeping?: boolean
}

export const power = {
  /** Closes every game and app, then suspends. Throws the backend's sentence. */
  rest: () => postDetailed<{ ok: boolean; forced: number }>('/power/rest'),
  state: () => get<PowerState>('/power/state'),
}
