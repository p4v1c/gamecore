import { act, cleanup, render } from '@testing-library/react'
import { createElement } from 'react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { buildSdk } from '../lib/themeSdk'
import { createDialogs } from '../settings/dialog'

let now = 1000
beforeEach(() => { vi.spyOn(Date, 'now').mockImplementation(() => now) })
afterEach(() => { cleanup(); vi.restoreAllMocks() })
const press = (name: string) => act(() => { window.dispatchEvent(new CustomEvent(name)) })

// spec 10 R65
it('is not answered by the press that opened it, and owns the pad until it closes', () => {
  const { Dialog, useDialogOpen } = createDialogs(buildSdk('', { selectTheme: vi.fn(async () => {}) }))
  const run = vi.fn()
  let isOpen = false
  const Page = ({ dialog }: { dialog: boolean }) => {
    isOpen = useDialogOpen()
    return dialog ? createElement(Dialog as React.ComponentType<Record<string, unknown>>, { title: 'Forget?', actions: [{ id: 'yes', label: 'Yes', run }] }) : null
  }
  const { rerender } = render(<Page dialog />)
  expect(isOpen).toBe(true)
  now += 349
  press('gp:confirm')
  expect(run).not.toHaveBeenCalled()
  now += 1
  press('gp:confirm')
  expect(run).toHaveBeenCalledTimes(1)
  rerender(<Page dialog={false} />)
  expect(isOpen).toBe(false)
})
