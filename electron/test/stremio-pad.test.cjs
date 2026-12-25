/**
 * catalog/stremio/pad.js, without Stremio: when the pad's keyboard
 * opens over a text box, that it goes away, and that no other site opens. The page
 * and the pad are the test's.
 */
const assert = require('node:assert/strict')
const { readFileSync } = require('node:fs')
const path = require('node:path')
const { test } = require('node:test')
const vm = require('node:vm')

const SCRIPT = readFileSync(path.join(__dirname, '../../catalog/stremio/pad.js'), 'utf8')
const A = 0, B = 1, X = 2, L1 = 4, SELECT = 8, START = 9

/** Stremio's search page: its box takes the focus when the page opens. */
function searchPage(window = {}) {
  class HTMLElement extends EventTarget {}
  class HTMLTextAreaElement extends HTMLElement {}
  class HTMLInputElement extends HTMLElement {
    get value() { return this.text ?? '' }
    set value(text) { this.text = text }
  }
  const pad = { id: 'Xbox', axes: [0, 0], buttons: Array.from({ length: 17 }, () => ({ pressed: false })) }
  const page = new EventTarget(), box = new HTMLInputElement(), keyboard = new EventTarget(), keys = []
  const notes = [], done = [], location = {}
  let next, now = 0
  box.type = 'search'
  box.offsetParent = page
  box.addEventListener('keydown', (e) => keys.push(e.key))
  box.focus = () => {
    page.activeElement = box
    page.dispatchEvent(Object.defineProperty(new Event('focusin'), 'target', { value: box }))
  }
  Object.assign(keyboard, {
    isOpen: false,
    open() { this.isOpen = true },
    press(action) {                       // as keyboard.js: a <dialog> gives the focus back
      done.push(action)
      if (action !== 'submit' && action !== 'cancel') return
      this.isOpen = false
      box.focus()
      this.dispatchEvent(new CustomEvent('ps5-' + action, { detail: { value: 'metropolis' } }))
    },
  })
  Object.assign(page, {
    hasFocus: () => true,
    boxes: [box],
    querySelectorAll() { return this.boxes },
    createElement: (tag) => (tag === 'pad-keyboard' ? keyboard : {}),
    body: { append: (e) => e === keyboard || notes.push(e.textContent) },
  })
  vm.runInNewContext(SCRIPT, {
    window, location, document: page, setTimeout() {}, HTMLElement, HTMLInputElement, HTMLTextAreaElement, Event,
    KeyboardEvent: class extends Event { constructor(type, init) { super(type, init); this.key = init.key } },
    navigator: { getGamepads: () => [pad] }, performance: { now: () => now },
    requestAnimationFrame: (fn) => { next = fn }, setInterval() {}, clearInterval() {},
  })
  const frame = () => next(now += 16)
  const press = (button) => {
    pad.buttons[button].pressed = true; frame(); frame()
    pad.buttons[button].pressed = false; frame()
  }
  return { box, keyboard, keys, press, page, window, notes, done, location }
}

test('the keyboard opens with the search page, and one press closes it for good', () => {
  const { box, keyboard, keys, press } = searchPage()
  box.focus()
  assert.equal(keyboard.isOpen, false, 'nobody pressed anything')
  press(L1)
  box.focus()
  assert.equal(keyboard.isOpen, true)
  press(B)
  assert.equal(keyboard.isOpen, false, 'the focus it gave back opened it again')
  press(A)
  assert.equal(keyboard.isOpen, true)
  press(START)
  box.focus()                             // the results are a new page: its box again
  assert.equal(keyboard.isOpen, false)
  assert.deepEqual([box.value, keys], ['metropolis', ['Enter']])
})

test('a link to another site opens nothing: no pad works in Windows\' browser', () => {
  const { page, window, notes } = searchPage()
  const click = (link) => {
    const e = Object.defineProperty(new Event('click', { cancelable: true }), 'target', { value: { closest: () => link } })
    page.dispatchEvent(e)
    return e.defaultPrevented
  }
  assert.equal(window.open('https://www.imdb.com/'), null)
  assert.equal(click({}), true)
  assert.equal(click(null), false, 'Stremio\'s own links work')
  assert.equal(notes.length, 2)
  assert.match(notes[0], /phone or a computer/)
})

test('Select calls the keyboard from anywhere', () => {
  const { page, press, keyboard, location } = searchPage()
  press(SELECT)
  assert.equal(keyboard.isOpen, true)
  press(B)
  page.boxes = []
  press(SELECT)
  assert.equal(location.hash, '#/search')
})

test('X erases on both systems', () => {
  for (const [window, button] of [[{ chrome: {} }, X], [{}, 3]]) {
    const { press, done } = searchPage(window)
    press(SELECT)
    press(button)
    assert.deepEqual(done, ['erase'])
  }
})
