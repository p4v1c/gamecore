/** The list of the default library. Only the rows on the screen are in the page: a library can have thousands. */
import { useLayoutEffect, useMemo, useRef, useState } from 'react'
import { fmtTime, fmtDate, hexToRgb } from '../ui'
import { formatGameName } from '../../lib/formatGameName'
import { playtimeKey } from './playtimeKey'
import type { LibraryViewProps } from './types'

/** Drawn beyond each edge, for a step or a turn of the wheel. */
const MARGIN = 5

/** What a row takes with its texts, border included: an extension, a date, or neither. */
const HEIGHT = { extension: 69, date: 68, plain: 48 }

type Props = Pick<LibraryViewProps, 'games' | 'playtime' | 'selectedIdx' | 'color' | 'onSelect'> & {
  children?: React.ReactNode
}

export default function GameList({ games, playtime, selectedIdx, color, onSelect, children }: Props) {
  const rgb = hexToRgb(color)
  const box = useRef<HTMLDivElement>(null)
  const [seen, setSeen] = useState({ top: 0, height: window.innerHeight })
  const look = () => {
    if (box.current) setSeen({ top: box.current.scrollTop, height: box.current.clientHeight || window.innerHeight })
  }

  const heights = useMemo(() => games.map(game => game.ext ? HEIGHT.extension
    : playtime[playtimeKey(game)]?.last_played ? HEIGHT.date : HEIGHT.plain), [games, playtime])
  /** Where each row starts, and where the last one ends. */
  const tops = useMemo(() => {
    const starts = [0]
    for (const height of heights) starts.push(starts[starts.length - 1] + height)
    return starts
  }, [heights])

  // The cursor stays on the screen.
  useLayoutEffect(() => {
    const list = box.current
    if (!list || selectedIdx >= games.length) return
    const top = tops[selectedIdx], bottom = tops[selectedIdx + 1]
    if (top < list.scrollTop) list.scrollTop = top
    else if (bottom > list.scrollTop + list.clientHeight) list.scrollTop = bottom - list.clientHeight
    look()
  }, [selectedIdx, tops])   // eslint-disable-line react-hooks/exhaustive-deps

  useLayoutEffect(() => {
    window.addEventListener('resize', look)
    return () => window.removeEventListener('resize', look)
  }, [])

  const end = tops[games.length]
  const atOrAfter = (y: number) => {
    const row = tops.findIndex(top => top >= y)
    return row < 0 ? games.length : row
  }
  const first = Math.max(0, atOrAfter(Math.min(seen.top, end)) - MARGIN)
  const last = Math.min(games.length, atOrAfter(seen.top + seen.height) + MARGIN)

  return (
    <div ref={box} onScroll={look} style={{ width: 340, flexShrink: 0, overflowY: 'auto', borderRight: '1px solid rgba(255,255,255,0.06)', background: 'rgba(9,9,15,0.3)' }}>
      {children}
      <div style={{ height: tops[first] }} />
      {games.slice(first, last).map((g, n) => {
        const i = first + n
        const pt = playtime[playtimeKey(g)]
        const isSel = i === selectedIdx
        return (
          <div
            key={playtimeKey(g)}
            data-game={g.filename}
            onClick={() => onSelect(i)}
            style={{
              display: 'flex', alignItems: 'center', gap: 14, padding: '12px 18px',
              height: heights[i], boxSizing: 'border-box',
              cursor: 'pointer', borderBottom: '1px solid rgba(255,255,255,0.04)',
              background: isSel ? `rgba(${rgb},0.1)` : 'transparent',
              borderLeft: isSel ? `3px solid ${color}` : '3px solid transparent',
              transition: 'all 0.15s',
            }}
          >
            <div style={{ flex: 1, minWidth: 0 }}>
              <div style={{
                fontSize: 15, fontWeight: 600, whiteSpace: 'nowrap',
                overflow: 'hidden', textOverflow: 'ellipsis',
                color: isSel ? '#fff' : 'var(--gc-ink-2)',
              }}>{formatGameName(g.display_name)}</div>
              {g.ext && (
                <div style={{ fontSize: 14, color: 'var(--gc-ink-3)', marginTop: 3 }}>
                  {g.ext}
                </div>
              )}
            </div>
            <div style={{ textAlign: 'right', flexShrink: 0 }}>
              <div style={{ fontSize: 15, fontWeight: 600, color: isSel ? color : 'var(--gc-ink-3)' }}>
                {pt && pt.total_secs > 0 ? fmtTime(pt.total_secs) : '—'}
              </div>
              <div style={{ fontSize: 14, color: 'var(--gc-ink-3)', marginTop: 2 }}>
                {pt?.last_played ? fmtDate(pt.last_played) : ''}
              </div>
            </div>
          </div>
        )
      })}
      <div style={{ height: end - tops[last] }} />
    </div>
  )
}
