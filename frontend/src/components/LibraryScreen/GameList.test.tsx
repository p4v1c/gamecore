import { cleanup, fireEvent, render } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'
import type { GameEntry } from '../../api'
import GameList from './GameList'

afterEach(cleanup)

const many = Array.from({ length: 2000 }, (_, i) =>
  ({ filename: `game-${i}.rom`, display_name: `Game ${i}`, path: `/${i}`, size: 1, ext: i % 3 ? 'ROM' : '' }) as GameEntry)
const draw = (games: GameEntry[], selectedIdx = 0, playtime = {}) => (
  <GameList games={games} playtime={playtime} selectedIdx={selectedIdx} color="#b8501b" onSelect={onSelect} />
)
const onSelect = vi.fn()
const rows = (box: HTMLElement) => [...box.querySelectorAll<HTMLElement>('[data-game]')]

it('has fewer than 60 rows in the page for 2000 games, the cursor among them', () => {
  const { container, rerender } = render(draw(many))
  const list = container.firstElementChild as HTMLElement
  const whole = list.scrollHeight
  for (const cursor of [0, 1, 40, 1000, 1999, 3]) {
    rerender(draw(many, cursor))
    expect(rows(container).length).toBeLessThan(60)
    expect(rows(container).map(row => row.dataset.game)).toContain(`game-${cursor}.rom`)
  }
  expect(list.scrollHeight).toBe(whole)
})

it('draws the rows it is scrolled to, and chooses the one that is clicked', () => {
  const { container } = render(draw(many))
  const list = container.firstElementChild as HTMLElement
  list.scrollTop = 50_000
  fireEvent.scroll(list)
  expect(rows(container).length).toBeLessThan(60)
  const row = rows(container)[7]
  fireEvent.click(row)
  expect(onSelect).toHaveBeenCalledWith(Number(row.dataset.game!.match(/\d+/)![0]))
})

it('keeps the time of two games of the same name apart', () => {
  const same = ['nes', 'gba'].map(system_id => ({ ...many[1], system_id }))
  const played = { 'gba:game-1.rom': { total_secs: 7200, last_played: null } }
  const { container } = render(draw(same, 0, played))
  expect(rows(container)).toHaveLength(2)
  expect(rows(container)[0].textContent).toContain('—')
  expect(rows(container)[1].textContent).toContain('2h')
})
