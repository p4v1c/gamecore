/** What a shipped theme's sheet and manifest must hold. Read as text: jsdom applies no external sheet and lays nothing out. */
import { describe, expect, it } from 'vitest'
import { DefaultSettingsPages } from '../components/defaults'

// Named by a variable: the project has no Node types.
const fs = 'node:fs'
const { existsSync, readdirSync, readFileSync } = await import(/* @vite-ignore */ fs)

const THEMES = '../themes'
const SHIPPED = ['jelly', 'orbit', 'shelf', 'summer']
const read = (path: string): string => readFileSync(path, 'utf8')

/** A sheet as the browser applies it, its @imports in place and its comments out. */
function readSheet(path: string): string {
  const folder = path.slice(0, path.lastIndexOf('/'))
  return read(path)
    .replace(/\/\*[\s\S]*?\*\//g, '')
    .replace(/^\s*@import\s+url\("([^"]+)"\);/gm, (_, file: string) => readSheet(`${folder}/${file}`))
}

/** [selector, body without spaces] of every rule. */
const rulesOf = (sheet: string) =>
  [...sheet.matchAll(/([^{}]+)\{([^{}]*)\}/g)].map(([, selector, body]) => [selector.trim(), body.replace(/\s/g, '')])

function filesUnder(folder: string, extension: RegExp): string[] {
  return readdirSync(folder, { withFileTypes: true }).flatMap((entry: { name: string; isDirectory: () => boolean }) => {
    const path = `${folder}/${entry.name}`
    if (entry.name === 'node_modules') return []
    return entry.isDirectory() ? filesUnder(path, extension) : extension.test(entry.name) ? [path] : []
  })
}

const sheets = Object.fromEntries(SHIPPED.map(id => [id, readSheet(`${THEMES}/${id}/theme.css`)]))
const manifests = Object.fromEntries(SHIPPED.map(id => [id, JSON.parse(read(`${THEMES}/${id}/theme.json`))]))

/** Every `const NAME = 123` of a theme. */
function numbersOf(id: string): Record<string, number> {
  const found: Record<string, number> = {}
  for (const file of filesUnder(`${THEMES}/${id}`, /\.js$/))
    for (const [, name, value] of read(file).matchAll(/^(?:export\s+)?const\s+([A-Z][A-Z0-9_]*)\s*=\s*(\d+)\s*$/gm))
      found[name] ??= Number(value)
  return found
}

/** The tags of the options of its session menu, which the host marks `data-active`. */
function optionTags(id: string): string[] {
  const view = ['lib', 'views'].map(folder => `${THEMES}/${id}/${folder}/session.js`).find(existsSync)!
  return read(view).split('<').filter(tag => /data-active=\$\{\s*actionIdx/.test(tag))
}

/** The classes whose marked state its sheet draws. */
const drawnActive = (id: string) => [...sheets[id].matchAll(/\.([\w-]+)\s*\[data-active/g)].map(([, name]) => name)

it('checks every theme that ships', () => {
  const folders = readdirSync(THEMES).filter((name: string) => !/^[._]/.test(name))
  expect(folders.sort()).toEqual(SHIPPED)
})

// A backtick inside a comment of an html`` template ends the template: the file looks right and the theme does not load.
it('every module of every theme loads', async () => {
  const modules = import.meta.glob('../../../themes/*/**/*.js')
  expect(Object.keys(modules).length).toBeGreaterThan(80)
  await Promise.all(Object.values(modules).map(load => load()))
})

describe.each(SHIPPED)('%s', id => {
  it('reaches every settings page, and names none that does not exist', () => {
    expect([...manifests[id].settings.pages].sort()).toEqual(Object.keys(DefaultSettingsPages).sort())
  })

  it('leads to the mapping wizard from its controller screen', () => {
    const views = filesUnder(`${THEMES}/${id}/views`, /\.js$/).map(read).join('\n')
    expect(views).toMatch(/GamepadView\}\s+\.\.\.\$\{|onClick=\$\{onRemap\}/)
  })

  it('animates for as long as it asks the host to hold a launch', () => {
    const hold = manifests[id].launch?.ms
    if (hold !== undefined) expect(Object.values(numbersOf(id))).toContain(hold)
  })

  it('draws its handover from the transition of the store', () => {
    const view = ['ceremony', 'warp'].map(name => `${THEMES}/${id}/views/${name}.js`).find(existsSync)
    if (view) expect(read(view)).toContain('s.transition')
  })

  it('shows which option of the session menu the pad is on', () => {
    const marked = optionTags(id).join(' ')
    expect(drawnActive(id).filter(name => new RegExp(`(?<![\\w-])${name}(?![\\w-])`).test(marked))).not.toEqual([])
  })

  it('draws the action that cannot be undone apart when the pad is on it', () => {
    const danger = /[\w-]*danger[\w-]*/g
    const marked = new Set(optionTags(id).join(' ').match(danger) ?? [])
    marked.delete('danger')                          // `action.danger`, the condition
    if (marked.size) expect(drawnActive(id).filter(name => marked.has(name))).not.toEqual([])
  })

  it('gives the details of a settings page a place when it takes a column away', () => {
    const columns = rulesOfBody(sheets[id])
    if (columns.some(value => tracks(value) < 3)) expect(sheets[id]).toMatch(/\.gcs-set-aside[^{}]*\{[^{}]*grid-column/)
  })

  it('fills the panel of the new profile keyboard', () => {
    expect(sheets[id]).toMatch(/--set-card-2|gcs-who-kb-panel\s*\{\s*background/)
  })
})

/** The columns each `.gcs-set-body` rule asks for. */
function rulesOfBody(sheet: string): string[] {
  return [...sheet.matchAll(/\.gcs-set-body[^{}]*\{[^{}]*?grid-template-columns:\s*([^;}]+)/g)].map(([, value]) => value)
}
/** `minmax(0, 1fr) 420px` is two. */
const tracks = (value: string) => value.trim().replace(/\([^()]*(\([^()]*\)[^()]*)*\)/g, '()').split(/\s+/).length

it('the settings of the host have three columns, and focus rings that need no theme colour', () => {
  const host = readSheet('src/settings/settings.css')
  expect(tracks(rulesOfBody(host)[0])).toBe(3)
  const rings = host.match(/box-shadow:[^;}]*/g) ?? []
  expect(rings.length).toBeGreaterThan(0)
  expect(rings.filter(ring => ring.includes('var(--set-bg)'))).toEqual([])
})

it.each([
  ['orbit', 'TRAVEL'], ['shelf', 'CLOSE'], ['summer', 'CLOSE'],
])('%s leaves the closed picture a moment before the game takes the screen', (id, name) => {
  const numbers = numbersOf(id)
  expect(numbers[`${name}_MS`]).toBe(numbers[`${name}_MOTION_MS`] + numbers[`${name}_SETTLE_MS`])
  expect(numbers[`${name}_SETTLE_MS`]).toBeGreaterThanOrEqual(100)
})

it('no spine of Shelf moves under a parked pointer', () => {
  expect(rulesOf(sheets.shelf).filter(([selector, body]) =>
    selector.includes(':hover') && selector.includes('cz-spine') && body.includes('transform'))).toEqual([])
})

it('Summer puts the hints of the profile question on glass', () => {
  expect(sheets.summer).toMatch(/\.summer-who \.gcs-who-hint \{[^}]*background/)
})

describe('Orbit draws the frame on the picture', () => {
  const rules = rulesOf(sheets.orbit)
  const bodies = (selector: RegExp) => rules.filter(([name]) => selector.test(name)).map(([, body]) => body).join(';')

  it('holds a launch for 400 ms at most', () => expect(manifests.orbit.launch?.ms ?? 0).toBeLessThanOrEqual(400))

  it('nothing sets the class its old ring rules wait for', () => {
    const code = [THEMES, 'src', '../electron'].flatMap(folder => filesUnder(folder, /\.(m?js|tsx?|html)$/))
    expect(code.filter(file => !file.endsWith('shippedThemes.test.ts') && read(file).includes('using-gamepad'))).toEqual([])
  })

  const padRules = rules.filter(([name]) => name.includes('.pad-focus') && !name.includes('using-gamepad'))
  it('no second ring round the whole tile', () => {
    expect(padRules.some(([name, body]) => /application-tile|game-tile|library-card/.test(name) && /outline:(none|0)/.test(body))).toBe(true)
  })
  it.each([
    ['application-tile', 'application-tile-image'], ['game-tile', 'tile-art'], ['library-card', 'img'],
  ])('a focused .%s rings its .%s', (tile, art) => {
    expect(padRules.some(([name, body]) => name.includes(tile) && name.includes(art) && body.includes('outline:'))).toBe(true)
  })
  it('a chosen card rings its picture', () => {
    expect(rules.some(([name, body]) => /library-card\.selected.*library-jacket.*img/s.test(name) && /outline:(?!0)/.test(body))).toBe(true)
  })
  it('the cell keeps a fixed shape, the picture its own', () => {
    expect(bodies(/\.library-jacket/)).toMatch(/aspect-ratio:[^;]*2\/3/)
    const picture = bodies(/\.library-jacket\s*>\s*img/)
    for (const part of ['max-width:100%', 'max-height:100%', 'width:auto', 'height:auto', 'border-radius:', 'border:1px'])
      expect(picture).toContain(part)
  })
  it('the two letters of a game without a picture fill the cell', () => {
    for (const cell of [/\.library-jacket\s*>\s*\.art-fallback/, /\.orbit-jacket\s*>\s*\.art-fallback/])
      expect(bodies(cell)).toMatch(/width:100%.*height:100%/)
    expect(bodies(/\.library-jacket\s*>\s*\.art-fallback/)).toContain('border-radius:')
  })
  it('the wrapper of a jacket has a box', () => expect(bodies(/\.orbit-jacket$/)).toMatch(/display:|position:/))
})
