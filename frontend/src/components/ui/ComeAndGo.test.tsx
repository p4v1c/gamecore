import { act, cleanup, render } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { ComeAndGo, Moving, spring } from './ComeAndGo'

beforeEach(() => { vi.useFakeTimers() })
afterEach(() => { cleanup(); vi.useRealTimers() })

const Panels = ({ names, oneAtATime }: { names: string[]; oneAtATime?: boolean }) => (
  <ComeAndGo oneAtATime={oneAtATime}>
    {names.map(name => <Moving key={name} from={{ opacity: 0 }} ms={100}>{name}</Moving>)}
  </ComeAndGo>
)
const wait = (ms: number) => act(() => { vi.advanceTimersByTime(ms) })

it('keeps a panel at its place for its way out', () => {
  const { container, rerender } = render(<Panels names={['a', 'b', 'c']} />)
  rerender(<Panels names={['a', 'c']} />)
  expect(container.textContent).toBe('abc')
  wait(99)
  expect(container.textContent).toBe('abc')
  wait(1)
  expect(container.textContent).toBe('ac')
})

it('keeps a panel that is called back while it leaves', () => {
  const { container, rerender } = render(<Panels names={['a']} />)
  const panel = container.firstElementChild
  rerender(<Panels names={[]} />)
  wait(50)
  rerender(<Panels names={['a']} />)
  wait(500)
  expect(container.firstElementChild).toBe(panel)
})

it('shows the next one, and only the latest asked, once the last is gone', () => {
  const { container, rerender } = render(<Panels oneAtATime names={['a']} />)
  rerender(<Panels oneAtATime names={['b']} />)
  rerender(<Panels oneAtATime names={['c']} />)
  expect(container.textContent).toBe('a')
  wait(100)
  expect(container.textContent).toBe('c')
})

it('draws a spring that passes its end and comes back to it', () => {
  const points = spring(400, 30, 500).slice(7, -1).split(', ').map(Number)
  expect(points[0]).toBe(0)
  expect(points[points.length - 1]).toBe(1)
  expect(Math.max(...points)).toBeGreaterThan(1)
  expect(points[points.length - 2]).toBeCloseTo(1, 2)
})
