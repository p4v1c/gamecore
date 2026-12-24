// Letters for somebody who holds a pad. A real keyboard types into the field itself.
import { h, sheet } from './wizard.js'

const LOWER = [...'1234567890qwertyuiopasdfghjkl-zxcvbnm._/']
const SIGNS = [...'1234567890!"#$%&\'()*+,-./:;<=>?@[\\]^_`{|']
const MORE = [...'}~éèêëàâäùûüîïôöçñßæøåáíóúìòãõÿœ€£§°µ¿¡']

/** Opens over the page, and writes into `input` when it is confirmed. */
export function openKeyboard(input, title) {
  let text = input.value
  let isUpper = false
  let page = 0
  const isSecret = input.type === 'password'
  let isShown = !isSecret
  const typed = h('div', { className: 'typed' })
  const keys = h('div', { className: 'keys' })

  const draw = () => {
    typed.textContent = isShown ? text : '•'.repeat([...text].length)
    const letters = [LOWER, SIGNS, MORE][page].map(letter => (isUpper && letter !== 'ß' ? letter.toUpperCase() : letter))
    if (keys.childElementCount === letters.length) {
      // The same buttons stay, and so does the focus.
      letters.forEach((letter, index) => { keys.children[index].textContent = letter })
      return
    }
    keys.replaceChildren(...letters.map(() => h('button', { onclick: event => { text += event.target.textContent; draw() } })))
    draw()
  }
  const done = () => {
    input.value = text
    input.dispatchEvent(new Event('input'))
    close()
  }
  const close = sheet(title, [typed, keys], [
    ['Done', done, 'main'],
    ['Delete', () => { text = [...text].slice(0, -1).join(''); draw() }],
    ['Space', () => { text += ' '; draw() }],
    ['Capitals', () => { isUpper = !isUpper; draw() }],
    ['Signs', () => { page = (page + 1) % 3; draw() }],
    ...(isSecret ? [['Show', () => { isShown = !isShown; draw() }]] : []),
  ], () => input.focus())
  draw()
  keys.children[10].focus()
}
