/** What the mapping wizard is drawn with. */
import type { CSSProperties, ReactNode } from 'react'

/**
 * One illustrated button. Deliberately a drawing and not a word: the player may
 * not read English, and "the big centre button" is a paragraph where a picture
 * is instant.
 */
export function Glyph({ field, holding }: { field: string; holding: boolean }) {
  const art: Record<string, { face: string; where: string }> = {
    a: { face: '✕', where: 'bottom' }, b: { face: '○', where: 'right' },
    x: { face: '□', where: 'left' }, y: { face: '△', where: 'top' },
    dpup: { face: '▲', where: 'dpad' }, dpdown: { face: '▼', where: 'dpad' },
    dpleft: { face: '◀', where: 'dpad' }, dpright: { face: '▶', where: 'dpad' },
    leftshoulder: { face: 'L1', where: 'shoulder' },
    rightshoulder: { face: 'R1', where: 'shoulder' },
    lefttrigger: { face: 'L2', where: 'trigger' },
    righttrigger: { face: 'R2', where: 'trigger' },
    back: { face: '⊟', where: 'centre' }, start: { face: '≡', where: 'centre' },
    guide: { face: '⌂', where: 'centre' },
    leftstick: { face: 'L3', where: 'stick' }, rightstick: { face: 'R3', where: 'stick' },
    leftx: { face: '↔', where: 'stick' }, lefty: { face: '↕', where: 'stick' },
    rightx: { face: '↔', where: 'stick' }, righty: { face: '↕', where: 'stick' },
  }
  const g = art[field] ?? { face: '?', where: '' }
  return (
    <div style={{
      ...S.glyph,
      transform: holding ? 'scale(0.92)' : 'scale(1)',
      borderColor: holding ? 'var(--gc-accent, #b8501b)' : 'rgba(255,255,255,0.18)',
    }}>
      <span style={S.glyphFace}>{g.face}</span>
      <span style={S.glyphWhere}>{g.where}</span>
    </div>
  )
}

export function Centered({ title, detail, children }: {
  title: string; detail?: string; children?: ReactNode
}) {
  return (
    <div style={S.centered}>
      <div style={S.title}>{title}</div>
      {detail && <div style={S.detail}>{detail}</div>}
      {children}
    </div>
  )
}

export const S: Record<string, CSSProperties> = {
  frame: {
    position: 'fixed', inset: 0, zIndex: 900, background: 'rgba(8,8,14,0.97)',
    display: 'flex', flexDirection: 'column', alignItems: 'center',
    justifyContent: 'center', padding: 40, fontFamily: 'inherit',
  },
  header: {
    position: 'absolute', top: 32, left: 40, right: 40, display: 'flex',
    justifyContent: 'space-between', alignItems: 'center',
  },
  pad: { fontSize: 15, color: 'var(--gc-ink-2)', fontWeight: 700 },
  counter: { fontSize: 15, color: 'var(--gc-ink-3)' },
  bar: {
    position: 'absolute', top: 62, left: 40, right: 40, height: 3,
    borderRadius: 2, background: 'rgba(255,255,255,0.07)', overflow: 'hidden',
  },
  barFill: {
    height: '100%', background: 'var(--gc-accent, #b8501b)',
    transition: 'width 180ms ease',
  },
  stage: { display: 'flex', flexDirection: 'column', alignItems: 'center', gap: 18 },
  glyph: {
    width: 148, height: 148, borderRadius: 28, display: 'flex',
    flexDirection: 'column', alignItems: 'center', justifyContent: 'center',
    gap: 6, border: '2px solid rgba(255,255,255,0.18)',
    background: 'rgba(255,255,255,0.04)', transition: 'all 120ms ease',
  },
  glyphFace: { fontSize: 56, color: '#fff', lineHeight: 1 },
  glyphWhere: {
    fontSize: 15,
    color: 'var(--gc-ink-3)',
  },
  ask: { fontSize: 26, fontWeight: 700, color: '#fff', textAlign: 'center' },
  kind: { fontSize: 15, color: 'var(--gc-ink-3)' },
  seen: { fontSize: 14, color: 'var(--gc-ink-3)' },
  hints: {
    position: 'absolute', bottom: 72, display: 'flex', gap: 28,
    fontSize: 15, color: 'var(--gc-ink-2)', transition: 'opacity 400ms ease',
  },
  footer: {
    position: 'absolute', bottom: 36, fontSize: 14,
    color: 'var(--gc-ink-3)',
  },
  link: {
    background: 'none', border: 'none', color: 'var(--gc-ink-2)',
    fontSize: 14, cursor: 'pointer', textDecoration: 'underline',
    font: 'inherit', padding: 0,
  },
  centered: {
    display: 'flex', flexDirection: 'column', alignItems: 'center', gap: 16,
    maxWidth: 680, textAlign: 'center',
  },
  title: { fontSize: 24, fontWeight: 700, color: '#fff' },
  detail: { fontSize: 14, color: 'var(--gc-ink-2)', lineHeight: 1.6 },
  lineBox: {
    display: 'flex', flexDirection: 'column', gap: 6, maxWidth: 640,
    maxHeight: 140, overflowY: 'auto', width: '100%',
  },
  line: {
    fontSize: 14, color: 'var(--gc-ink-3)', background: 'rgba(255,255,255,0.04)',
    padding: '6px 10px', borderRadius: 6, wordBreak: 'break-all', textAlign: 'left',
  },
  review: {
    display: 'grid', gridTemplateColumns: '1fr 1fr', gap: '4px 20px',
    width: '100%', maxHeight: 260, overflowY: 'auto', margin: '4px 0',
  },
  reviewRow: {
    display: 'flex', justifyContent: 'space-between', alignItems: 'center',
    gap: 10, padding: '3px 8px', borderRadius: 6,
    background: 'rgba(255,255,255,0.03)',
  },
  reviewField: { fontSize: 14, color: 'var(--gc-ink-2)' },
  reviewToken: { fontSize: 14, color: 'var(--gc-accent-bright, #f8cfa9)' },
  absent: { color: 'var(--gc-ink-3)', fontStyle: 'italic' },
  buttons: { display: 'flex', gap: 12, marginTop: 6 },
  button: {
    padding: '10px 22px', borderRadius: 10, fontSize: 15, fontWeight: 700,
    color: '#fff', background: 'rgba(255,255,255,0.07)',
    border: '1px solid rgba(255,255,255,0.14)', cursor: 'pointer', font: 'inherit',
  },
  primary: {
    background: 'var(--gc-accent, #b8501b)', borderColor: 'transparent',
  },
  // Which button the pad will press. A ring rather than a colour change: the
  // primary button is already coloured, and selection has to read on both.
  selected: {
    outline: '2px solid var(--gc-accent-bright, #f8cfa9)', outlineOffset: 3,
  },
  contribute: {
    fontSize: 14, color: 'var(--gc-ink-3)', maxWidth: 460, lineHeight: 1.6,
  },
}
