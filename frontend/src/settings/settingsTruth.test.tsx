/** Settings → System and Audio say what really happened, not what was asked. */
import { act, cleanup, render, waitFor } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { buildSdk } from '../lib/themeSdk'
import { createAudioPage } from '../settings/audio'
import { createDisplayPage } from '../settings/display'
import { createRows } from '../settings/rows'
import { createSettings } from '../settings/screen'
import { createSystemPage } from '../settings/system'

const listeners = vi.hoisted(() => new Map<string, ((data: unknown) => void)[]>())
vi.mock('../hooks/useWebSocket', () => ({
  onWsEvent: (name: string, fn: (d: unknown) => void) => { listeners.set(name, [...(listeners.get(name) ?? []), fn]); return () => {} },
}))
const emit = (name: string, data: unknown) => act(async () => { listeners.get(name)?.forEach(fn => fn(data)) })
const press = (name: string) => act(async () => { window.dispatchEvent(new CustomEvent(`gp:${name}`)) })
type Page = React.ComponentType<{ active: boolean; onLeave: () => void }>

function open(create: typeof createSystemPage, answer: (url: string, post: boolean, body?: unknown) => unknown) {
  Element.prototype.scrollIntoView = () => {}
  vi.stubGlobal('fetch', vi.fn(async (url: string, init?: { method?: string; body?: string }) => ({
    ok: true, status: 200, statusText: 'OK', json: async () => answer(String(url), init?.method === 'POST', init?.body && JSON.parse(init.body)) ?? {},
  })))
  const sdk = buildSdk('', { selectTheme: vi.fn(async () => {}) })
  const Shown = create(sdk, createRows(sdk)) as Page
  return render(<Shown active onLeave={() => {}} />).container
}
afterEach(() => { cleanup(); listeners.clear(); vi.unstubAllGlobals() })

it('a failed update frees the button and says why', async () => {
  const page = open(createSystemPage, (url) => (url.endsWith('/update/status') ? { running: true } : undefined))
  await waitFor(() => expect(page.textContent).toContain('Working…'))
  await emit('update:log', { line: '[update] ERROR: the download is not the published file' })
  await emit('update:done', { success: false, code: 1 })
  expect(page.textContent).not.toContain('Working…')
  expect(page.textContent).toContain('Not updated, nothing has changed. the download is not the published file')
})

// spec 10 R68
it('a version put back after its restart is told, and one refused before it too', async () => {
  let failed = ''
  const page = open(createSystemPage, (url) => {
    if (url.endsWith('/update/status')) return { running: false, ...(failed ? { failed } : {}) }
    if (url.endsWith('/update/check')) return { update_available: true, current: 'v0.1.10', latest: 'v0.1.11' }
  })
  await waitFor(() => expect(page.textContent).toContain('System update'))
  await press('confirm')
  await waitFor(() => expect(page.textContent).toContain('v0.1.11 is available.'))
  expect(page.textContent).not.toContain('vv')
  vi.useFakeTimers()
  await emit('update:done', { success: true, code: 0 })
  failed = 'v0.1.11'
  await act(async () => { await vi.advanceTimersByTimeAsync(5000) })
  vi.useRealTimers()
  expect(page.textContent).toContain('v0.1.11 could not be installed. This box keeps the version it had.')
  cleanup()
  const again = open(createSystemPage, (url) => (url.endsWith('/update/status') ? { running: false, failed } : undefined))
  await waitFor(() => expect(again.textContent).toContain('v0.1.11 could not be installed.'))
})

it('a disk plugged while the page is open can be ejected from it', async () => {
  let volumes: unknown[] = []
  const page = open(createSystemPage, (url) => (url.endsWith('/storage/volumes') ? { volumes } : undefined))
  await waitFor(() => expect(page.textContent).toContain('System update'))
  volumes = [{ device: 'F:', name: 'F:', label: 'Mes Jeux', size: '2.0G', mounted: true, stable_path: 'volumes/mes-jeux' }]
  await emit('storage:mounted', {})
  await waitFor(() => expect(page.textContent).toContain('Mes Jeux'))
  volumes = []
  await emit('storage:removed', {})
  await waitFor(() => expect(page.textContent).not.toContain('Mes Jeux'))
})

it('a disk pulled after its eject leaves the page, although nothing says it', async () => {
  let volumes: unknown[] = [{ device: 'F:', name: 'F:', label: 'Mes Jeux', size: '2.0G', mounted: false }]
  vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] })
  const page = open(createSystemPage, (url) => (url.endsWith('/storage/volumes') ? { volumes } : undefined))
  await waitFor(() => expect(page.textContent).toContain('Mes Jeux'))
  volumes = []
  await act(async () => { await vi.advanceTimersByTimeAsync(5000) })
  vi.useRealTimers()
  await waitFor(() => expect(page.textContent).not.toContain('Mes Jeux'))
})

// spec 10 R67
it('an output Windows refuses is not shown as chosen, and one it takes brings its own volume', async () => {
  let chosen = 'tv', refuse = true
  const volumes: Record<string, number> = { tv: 80, speakers: 25 }
  const page = open(createAudioPage, (url, post) => {
    if (post && url.endsWith('/audio/sink')) { if (!refuse) chosen = 'speakers'; return { ok: !refuse } }
    if (url.endsWith('/audio/sinks')) return ['tv', 'speakers'].map(id => ({ id, name: `the ${id}`, default: id === chosen }))
    if (url.endsWith('/audio')) return { volume: volumes[chosen], muted: false }
  })
  await waitFor(() => expect(page.textContent).toContain('the tv'))
  await press('dpad-right')
  await waitFor(() => expect(page.textContent).toContain('Could not change the output.'))
  await waitFor(() => expect(page.textContent).toContain('the tv'))
  refuse = false
  await press('dpad-right')
  await waitFor(() => expect(page.textContent).toContain('25'))
  expect(page.textContent).toContain('the speakers')
})

it('the list on the left counts what was just installed', async () => {
  let installed = false
  const page = open(createSettings as unknown as typeof createSystemPage, (url) =>
    (url.endsWith('/catalog') ? [{ id: 'nes', label: 'NES', kind: 'emulator', installed }] : url.endsWith('/bios') ? [] : undefined))
  await waitFor(() => expect(page.textContent).toContain('0 installed'))
  installed = true
  await emit('catalog:done', { id: 'nes', success: true })
  await waitFor(() => expect(page.textContent).toContain('1 installed'))
})

it('the list on the left names who plays after a switch', async () => {
  let active = 'a'
  const page = open(createSettings as unknown as typeof createSystemPage, (url) =>
    (url.endsWith('/profiles') ? { active, profiles: [{ id: 'a', name: 'Max' }, { id: 'b', name: 'Sam' }] } : undefined))
  await waitFor(() => expect(page.textContent).toContain('Max'))
  active = 'b'
  await emit('profiles:changed', {})
  await waitFor(() => expect(page.textContent).toContain('Sam'))
})

it('the screen is named without its Windows device path', async () => {
  const mode = { width: 1920, height: 1080, rate: 60 }
  const page = open(createDisplayPage, (url) =>
    (url.includes('/display') ? { output: '\\\\.\\DISPLAY1', current: mode, modes: [mode], supported: true } : undefined))
  await waitFor(() => expect(page.textContent).toContain('DISPLAY1'))
  expect(page.textContent).not.toContain('\\')
})

describe('the applications that are playing', () => {
  type App = { id: string; name: string; kind: string; volume: number; muted: boolean; paused: boolean }
  const app = (id: string, more: Partial<App> = {}): App =>
    ({ id, name: id, kind: 'app', volume: 50, muted: false, paused: false, ...more })
  let apps: App[] | Error
  let sent: unknown[]
  const show = () => {
    sent = []
    const page = open(createAudioPage, (url, post, body) => {
      if (post && url.endsWith('/audio/app')) { sent.push(body); return { ok: true } }
      if (url.endsWith('/audio/apps')) { if (apps instanceof Error) throw apps; return apps }
      if (url.endsWith('/audio/sinks')) return [{ id: '1', name: 'TV', default: true }]
      if (url.endsWith('/audio')) return { volume: 60, muted: false }
    })
    return { page, focused: () => page.querySelector('[data-on="1"]')?.textContent ?? '' }
  }
  const nextPoll = () => act(async () => { await new Promise((r) => setTimeout(r, 1600)) })

  it('are listed under their names, and the pad turns one down and mutes it', async () => {
    apps = [app('snes', { kind: 'game', name: "Kirby's Dream Land" }), app('discord', { name: '<b>Discord</b>' })]
    const { page, focused } = show()
    await waitFor(() => expect(page.textContent).toContain("Kirby's Dream Land"))
    expect(page.textContent).toContain('<b>Discord</b>')
    for (let i = 0; i < 3; i++) await press('dpad-down')
    expect(focused()).toContain('Discord')
    await press('dpad-left')
    await press('dpad-left')
    expect(focused()).toContain('40%')
    await press('confirm')
    expect(focused()).toContain('Muted')
    await press('dpad-right')
    expect(focused()).toContain('45%')
    expect(sent).toEqual([{ app: 'discord', volume: 45 }, { app: 'discord', volume: 40 },
      { app: 'discord', muted: true }, { app: 'discord', volume: 45 }])
  })

  it('the cursor stays on its application when another one starts or ends above it', async () => {
    apps = [app('discord')]
    const { page, focused } = show()
    await waitFor(() => expect(page.textContent).toContain('discord'))
    await press('dpad-down')
    await press('dpad-down')
    expect(focused()).toContain('discord')
    apps = [app('a game', { kind: 'game' }), app('discord')]
    await nextPoll()
    expect(page.textContent).toContain('a game')
    expect(focused()).toContain('discord')
    apps = [app('discord')]
    await nextPoll()
    expect(focused()).toContain('discord')
  })

  it('one reading that fails keeps the list and the cursor, two say so', async () => {
    apps = [app('discord')]
    const { page, focused } = show()
    await waitFor(() => expect(page.textContent).toContain('discord'))
    await press('dpad-down')
    await press('dpad-down')
    apps = new Error('down')
    await nextPoll()
    expect(focused()).toContain('discord')
    await nextPoll()
    expect(page.textContent).toContain('Applications unavailable')
  })

  it.each([[[], 'No application is playing'], [new Error('down'), 'Applications unavailable']])(
    'nothing to list is said in words, and the rest of the page works', async (answer, said) => {
      apps = answer as App[] | Error
      const { page } = show()
      await waitFor(() => expect(page.textContent).toContain(said))
      expect(page.textContent).toContain('60%')
    })
})
