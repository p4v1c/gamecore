/**
 * Which system this box runs, and what it can do (`GET /sysinfo`).
 *
 * The one place the interface asks: a sentence that differs is chosen by
 * `platform`, a section that may be absent by `capabilities`.
 */
import { useEffect, useState } from 'react'
import { api, type SysInfo } from '../api'

export interface Box {
  platform: 'linux' | 'windows' | ''
  capabilities: { bezels: boolean; restMode: boolean; wifi: boolean; desktop: boolean }
}

/** Until the box has answered: no section is promised. */
const UNKNOWN: Box = { platform: '', capabilities: { bezels: false, restMode: false, wifi: false, desktop: false } }

let known: Box | null = null
let asked: Promise<Box> | null = null

const boxOf = (info: SysInfo): Box => ({
  platform: info.platform ?? '',
  capabilities: { ...UNKNOWN.capabilities, ...info.capabilities },
})

/** Asked once; a failure is asked again by the next caller. */
export function askBox(): Promise<Box> {
  asked ??= api.sysinfo().then(info => (known = boxOf(info)), () => { asked = null; return UNKNOWN })
  return asked
}

/** A box that is ready answers well under this; the server allows a slow disk or network 10 s. */
export const PLATFORM_WAIT_MS = 300

/**
 * The system, for a theme that is being built: a start never waits for a slow
 * box. Without its answer the browser says it, which on a box is the same PC.
 */
export async function askPlatform(): Promise<Box['platform']> {
  const late = new Promise<Box>(resolve => { setTimeout(() => resolve(UNKNOWN), PLATFORM_WAIT_MS) })
  const { platform } = await Promise.race([askBox(), late])
  if (platform) return platform
  const { userAgent } = navigator
  return userAgent.includes('Windows') ? 'windows' : userAgent.includes('Linux') ? 'linux' : ''
}

/** What is known now, for code that runs after `askBox` was awaited. */
export const boxNow = (): Box => known ?? UNKNOWN

export function useBox(): Box {
  const [box, setBox] = useState(boxNow)
  useEffect(() => {
    let live = true
    askBox().then(answer => { if (live) setBox(answer) })
    return () => { live = false }
  }, [])
  return box
}

/** Tests only. */
export function forgetBox(): void { known = null; asked = null }
