import { cleanup, render, screen } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'
import ErrorBoundary from '../components/ErrorBoundary'
import { loadTheRest, onDemand } from './onDemand'

afterEach(() => { cleanup(); vi.restoreAllMocks() })

it('loads a screen when it is opened', async () => {
  const load = vi.fn(async () => ({ name }: { name: string }) => <p>{name}</p>)
  const Screen = onDemand(load)
  expect(load).not.toHaveBeenCalled()
  render(<Screen name="Settings" />)
  expect(await screen.findByText('Settings')).toBeTruthy()
})

it('draws at once what was loaded ahead', async () => {
  const load = vi.fn(async () => () => <p>Settings</p>)
  const Screen = onDemand(load)
  await loadTheRest()
  render(<Screen />)
  expect(screen.getByText('Settings')).toBeTruthy()
  expect(load).toHaveBeenCalledTimes(1)
})

it('hands a script that does not load to the error boundary', async () => {
  vi.spyOn(console, 'error').mockImplementation(() => {})
  const Screen = onDemand(async () => { throw new Error('gone') })
  render(<ErrorBoundary fallback={<p>Try again</p>}><Screen /></ErrorBoundary>)
  expect(await screen.findByText('Try again')).toBeTruthy()
})
