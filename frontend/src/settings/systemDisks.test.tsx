/** Settings → System, the external disks: a disk pulled before its last write is how a save is lost. */
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { createElement } from 'react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { api, type StorageVolume } from '../api'
import { buildSdk } from '../lib/themeSdk'
import { createRows } from '../settings/rows'
import { createSystemPage } from '../settings/system'

const disk = (name: string, over: Partial<StorageVolume> = {}): StorageVolume => ({
  name, device: `/dev/${name}`, label: name.toUpperCase(), uuid: name, fstype: 'ext4', size: '1T',
  mountpoint: `/run/media/${name} 1`, mounted: true, slug: name, stable_path: `/volumes/${name}`,
  keeps_permissions: true, saves_warning: '', ...over,
})

beforeEach(() => {
  Element.prototype.scrollIntoView = () => {}
  vi.stubGlobal('fetch', vi.fn(async () => ({ ok: true, status: 200, json: async () => ({}) })))
})
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals() })

async function draw(volumes: StorageVolume[]) {
  vi.spyOn(api.storage, 'list').mockResolvedValue({ ok: true, volumes } as never)
  const sdk = buildSdk('shelf', { selectTheme: vi.fn(async () => {}) })
  const Page = createSystemPage(sdk, createRows(sdk)) as React.ComponentType<{ active: boolean; onLeave: () => void }>
  render(createElement(Page, { active: true, onLeave: () => {} }))
  if (volumes.length) await waitFor(() => expect(screen.getByText(volumes[0].label)).toBeTruthy())
}
const ejectRow = async (label: string) => {
  const row = screen.getByText(label).closest('.gcs-row2')!
  await act(async () => { fireEvent.click(row) })
}

it('gives the path that stays when the disk is plugged again, never its mount point', async () => {
  await draw([disk('sdb1')])
  expect(document.body.textContent).toContain('/volumes/sdb1')
  expect(document.body.textContent).not.toContain('/run/media')
})

// spec 10 R69
it('ejects the disk of the row by its device', async () => {
  const unmount = vi.spyOn(api.storage, 'unmount').mockResolvedValue({ ok: true } as never)
  await draw([disk('sda1'), disk('sdb1'), disk('sdc1', { mounted: false })])
  await ejectRow('SDC1')
  expect(unmount).not.toHaveBeenCalled()
  await ejectRow('SDB1')
  await waitFor(() => expect(unmount.mock.calls).toEqual([['/dev/sdb1']]))
  await waitFor(() => expect(document.body.textContent).toContain('Safe to remove SDB1.'))
})

it('repeats the words of the system when a disk is busy', async () => {
  vi.spyOn(api.storage, 'unmount').mockRejectedValue(new Error('target is busy'))
  await draw([disk('sdb1')])
  await ejectRow('SDB1')
  await waitFor(() => expect(document.body.textContent).toContain('target is busy'))
})
