// The frame around the pages: where we are, back and next, dialogs, and the pad.
import { listen } from './pad.js'
import { openKeyboard } from './keyboard.js'
import { PAGES } from './pages.js'

/** An element. `children` that are empty are left out; text is never read as HTML. */
export function h(tag, { attributes = {}, ...props } = {}, ...children) {
  const element = Object.assign(document.createElement(tag), props)
  for (const [name, value] of Object.entries(attributes)) element.setAttribute(name, value)
  element.append(...children.flat().filter(child => child || child === 0))
  return element
}

export async function ask(path, body) {
  const options = body && { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) }
  const answer = await fetch(`/api/${path}`, options)
  if (!answer.ok) throw new Error(`The installer answered ${answer.status}. Open it again.`)
  return answer.json()
}

/** A dialog. `buttons`: words, what they do, class. Gives what closes it. */
export function sheet(title, content, buttons, onClose) {
  const before = document.activeElement
  const over = h('div', { className: 'over' })
  const close = () => {
    over.remove()
    if (before?.isConnected) before.focus()
    onClose?.()
  }
  over.close = close
  over.append(h('div', { className: 'sheet', attributes: { role: 'dialog', 'aria-modal': 'true', 'aria-label': title } },
    h('h2', {}, title), content,
    h('div', { className: 'row' }, buttons.map(([words, run, className = '']) => h('button', { onclick: run, className }, words)))))
  document.body.append(over)
  over.querySelector('.row button').focus()
  return close
}

/** Gives the words of the button that was chosen; the first one for "back". */
export const choose = (title, text, words) => new Promise(resolve => {
  let chosen = words[0]
  const close = sheet(title, h('p', {}, text), words.map(one => [one, () => { chosen = one; close() }]), () => resolve(chosen))
})

/** What was answered, by the names of install.conf, and what the PC said about itself. */
export const state = { pc: null, values: {}, webPassword: '', webPasswordAgain: '', logonPassword: '', addons: null, run: null }

/** For the engine: only what differs from what it would do by itself. */
export function answers() {
  const { proposed } = state.pc
  const given = Object.fromEntries(Object.entries(state.values).filter(([key, value]) => value !== (proposed[key] ?? '')))
  const signsIn = isConsole() && isWindows() && state.values.AUTOLOGON === '1'
  return {
    given,
    web_password: state.webPassword || null,
    logon_password: signsIn ? state.logonPassword : null,
  }
}

export const isConsole = () => state.values.CONSOLE_MODE === '1'
export const isWindows = () => state.pc.system === 'windows'

let at = 0
const main = document.getElementById('page')

export function show(index = at) {
  at = index
  const page = PAGES[at]
  main.replaceChildren(h('h1', {}, page.title), ...page.draw())
  main.scrollTop = 0
  document.getElementById('steps').replaceChildren(...PAGES.map(({ name }, step) =>
    h('li', { className: step < at ? 'done' : '', attributes: step === at ? { 'aria-current': 'step' } : {} }, name)))
  const button = document.createElement('button')
  const isLast = page.next === null
  document.getElementById('actions').replaceChildren(
    ...(isLast ? [] : [
      h('button', { id: 'next', className: 'main', onclick: next }, page.next ?? 'Next'),
      Object.assign(button, { textContent: at ? 'Back' : 'Quit', onclick: back }),
    ]),
    h('span', { className: 'hints' }, h('kbd', {}, 'A'), 'Choose', h('kbd', {}, 'B'), 'Back', !isLast && [h('kbd', {}, 'Start'), 'Next']))
  const first = main.querySelector('button:not(:disabled), input') ?? document.getElementById('next')
  first?.focus()
}

/** Words under the title: why the page cannot be left. */
export function complain(text) {
  main.querySelector('p.problem')?.remove()
  if (!text) return
  main.querySelector('h1').after(h('p', { className: 'problem', attributes: { role: 'alert' } }, text))
  main.scrollTop = 0
}

let isBusy = false
async function next() {
  if (isBusy || PAGES[at].next === null) return
  const button = document.getElementById('next')
  isBusy = button.disabled = true
  complain('')
  try {
    if (await (PAGES[at].leave?.() ?? true)) show(at + 1)
  } catch (error) {
    complain(error.message)
  } finally {
    isBusy = button.disabled = false
    // Chromium takes the focus from a button that is disabled: A would press nothing.
    if (document.activeElement === document.body) button.focus()
  }
}

async function back() {
  if (isBusy) return
  if (at > 0 && PAGES[at].next !== null) return show(at - 1)
  await quit()
}

export async function quit() {
  const isRunning = state.run?.is_running
  const words = isRunning ? ['Go on', 'Stop the install'] : ['Stay here', 'Quit']
  if (state.run?.outcome === undefined || state.run.outcome === null || isRunning) {
    const text = isRunning
      ? 'GameCore is not ready yet. If you stop now, open the installer again to finish: it keeps what is in place.'
      : 'Nothing was changed on this PC.'
    if (await choose('Leave the installer?', text, words) === words[0]) return
  }
  await ask('quit', { is_sure: true })
  close()
}

function act(what) {
  const over = [...document.querySelectorAll('.over')].at(-1)
  const focused = document.activeElement
  if (what === 'back') return over ? over.close() : back()
  if (what === 'next') return over ? over.querySelector('.main')?.click() : next()
  if (!focused.matches('input')) return focused.click()
  const title = focused.closest('.field').querySelector('span').textContent
  openKeyboard(focused, title)
}

/** Every second: it also tells the installer that its window is still there. */
async function follow() {
  try {
    const seen = state.run?.seen ?? 0
    const run = await ask(`progress?seen=${seen}`)
    const isNew = run.seen < seen
    state.run = { ...run, log: isNew ? run.log : [...(state.run?.log ?? []), ...run.log] }
    PAGES[at].follow?.(state.run)
  } catch {
    // The installer has ended, and nothing here can work without it.
    return close()
  }
  setTimeout(follow, 1000)
}

listen(act)
state.pc = await ask('pc').catch(error => ({ problem: error.message }))
if (state.pc.problem) {
  main.replaceChildren(h('h1', {}, 'GameCore cannot be installed on this PC'), h('p', { className: 'problem' }, state.pc.problem))
  document.getElementById('actions').replaceChildren(h('button', { onclick: quit, className: 'main' }, 'Quit'))
  document.querySelector('footer button').focus()
} else {
  state.values = { ...state.pc.proposed }
  // The first answer of somebody who was never asked.
  state.values.TRUST_NETWORK ??= '1'
  state.addons = ask('addons')
  state.addons.catch(() => {})
  show(0)
}
follow()
