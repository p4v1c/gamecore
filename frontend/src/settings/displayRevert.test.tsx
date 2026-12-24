/** Settings → Display: a mode nobody confirmed is not what the page goes on showing. */
import { act, cleanup, render } from '@testing-library/react'
import { createElement } from 'react'
import { afterEach, expect, it, vi } from 'vitest'
import { buildSdk } from '../lib/themeSdk'

// Through a variable path: plain .js, no declarations, and `npm run build` typechecks this file.
const DISPLAY = './display.js'
const { createDisplayPage } = await import(/* @vite-ignore */ DISPLAY)

type Row = { id: string; value?: number; options?: string[] }

afterEach(() => { cleanup(); vi.useRealTimers(); vi.unstubAllGlobals() })

it('shows the mode of the TV again once the time to confirm is over', async () => {
  vi.useFakeTimers()
  const modes = [{ width: 3840, height: 2160, rate: 60 }, { width: 1920, height: 1080, rate: 60 }]
  let current = modes[0]
  vi.stubGlobal('fetch', vi.fn(async (address: string) => {
    let body: unknown = { output: 'HDMI-1', current, modes }
    if (String(address).endsWith('/display/mode')) {
      current = modes[1]
      // The timer of the box, a little behind the one of the page.
      setTimeout(() => { current = modes[0] }, 3400)
      body = { ok: true, changed: true, revert_secs: 3 }
    } else if (String(address).endsWith('/display/scale')) body = {}
    return { ok: true, status: 200, json: async () => body }
  }))
  let rows: Row[] = []
  let set: (id: string, value: number) => void = () => {}
  let apply = () => {}
  const Rows = (props: { rows: Row[]; onSet: typeof set; onAct: () => void }) => {
    rows = props.rows; set = props.onSet; apply = props.onAct
    return null
  }
  const sdk = buildSdk('', { selectTheme: vi.fn(async () => {}) })
  render(createElement(createDisplayPage(sdk, Rows), { active: true, onLeave: () => {} }))
  // In small steps: the page sets its next timer when it is drawn.
  const wait = async (ms: number) => {
    for (let past = 0; past <= ms; past += 100) await act(async () => { await vi.advanceTimersByTimeAsync(100) })
  }
  const shown = () => { const row = rows.find(({ options }) => options?.some(o => o.includes('1920')))!; return row.options![row.value!] }
  await wait(0)
  expect(shown()).toContain('3840')
  const id = rows.find(({ options }) => options?.some(o => o.includes('1920')))!.id
  await act(async () => set(id, 1))
  await act(async () => apply())
  await wait(1000)
  expect(current).toBe(modes[1])
  await wait(8000)
  expect(shown()).toContain('3840')
})
