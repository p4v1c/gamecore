import { cleanup, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { api } from '../api'
import { askBox, boxNow, forgetBox, useBox } from './box'

beforeEach(forgetBox)
afterEach(() => { cleanup(); vi.restoreAllMocks(); forgetBox() })

const LINUX = { platform: 'linux', capabilities: { bezels: true, restMode: true, wifi: true, desktop: true } }

it('asks once for everybody', async () => {
  const sysinfo = vi.spyOn(api, 'sysinfo').mockResolvedValue(LINUX as never)
  await Promise.all([askBox(), askBox()])
  expect(sysinfo).toHaveBeenCalledTimes(1)
  expect(boxNow()).toEqual(LINUX)
})

it('promises nothing until the box answers, and asks again after a failure', async () => {
  const sysinfo = vi.spyOn(api, 'sysinfo').mockRejectedValueOnce(new Error('starting'))
  expect((await askBox()).capabilities.bezels).toBe(false)
  sysinfo.mockResolvedValue(LINUX as never)
  const Section = () => <p>{useBox().capabilities.bezels ? 'bezels' : 'nothing'}</p>
  render(<Section />)
  expect(screen.getByText('nothing')).toBeTruthy()
  expect(await screen.findByText('bezels')).toBeTruthy()
})
