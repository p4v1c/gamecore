/* Added to Stremio's own interface by the relay of routes.rs: a keyboard for the
 * pad, a pad that rests when nobody touches it, and no page of another site. */
(() => {
  // Pad navigation exists in Stremio but is off by default. Turned on once, the
  // way its own settings page does: a player who turns it off keeps it off.
  const on = setInterval(async () => {
    try {
      if (localStorage.getItem('__gc_pad')) return clearInterval(on)
      const settings = (await window.core?.getState('ctx'))?.profile?.settings
      if (!settings) return
      clearInterval(on)
      await window.core.dispatch({ action: 'Ctx', args: { action: 'UpdateSettings', args: { ...settings, gamepadSupport: true } } })
      localStorage.setItem('__gc_pad', '1')
    } catch { clearInterval(on) /* a future Stremio: its own switch still works */ }
  }, 300)

  // Stremio opens another site (IMDb, Plex, an add-on's settings) in the browser
  // of the system, over itself, and no pad works there.
  const elsewhere = () => {
    const note = document.createElement('div')
    note.textContent = 'This opens in a web browser: use a phone or a computer.'
    note.style = 'position:fixed;bottom:12vh;left:50%;transform:translate(-50%);z-index:9999;padding:.7em 1.2em;border-radius:9px;background:#000d;color:#fff;font:3vh sans-serif'
    document.body.append(note)
    setTimeout(() => note.remove(), 4000)
  }
  window.open = () => { elsewhere(); return null }
  document.addEventListener('click', (e) => {
    if (e.target.closest?.('a[target=_blank]')) { e.preventDefault(); elsewhere() }
  }, true)

  // A DualShock 4 also shows its motion sensors as a pad: that one never rests.
  const REST = 0.15           // sticks do not centre exactly, and Stremio acts from 0.05
  const read = navigator.getGamepads.bind(navigator)
  const real = () => [...read()].filter((p) => p && !/motion sensors/i.test(p.id))
  const calm = (pad) => new Proxy(pad, { get: (p, k) => {
    const v = p[k]
    return k === 'axes' ? v.map((a) => (Math.abs(a) < REST ? 0 : a)) : typeof v === 'function' ? v.bind(p) : v
  } })
  let kb = null
  // While the keyboard is open the pad is the keyboard's.
  navigator.getGamepads = () => (kb?.isOpen ? [] : real().map(calm))

  const isText = (e) => e instanceof HTMLTextAreaElement
    || (e instanceof HTMLInputElement && /^(text|search|email|password|url|tel|number|)$/.test(e.type))
  let field = null, down = new Set(), pressedAt = -Infinity, repeatAt = 0

  function open(target) {
    if (kb?.isOpen) return
    if (!kb) { kb = document.createElement('pad-keyboard'); document.body.append(kb); listen() }
    field = target
    kb.open({ value: target.value, type: target.type === 'password' ? 'password' : 'text', anchor: target, placeholder: target.placeholder })
  }
  function listen() {
    kb.addEventListener('ps5-submit', (e) => {
      const proto = field instanceof HTMLTextAreaElement ? HTMLTextAreaElement : HTMLInputElement
      Object.getOwnPropertyDescriptor(proto.prototype, 'value').set.call(field, e.detail.value)   // React reads the native setter
      field.dispatchEvent(new Event('input', { bubbles: true }))
      field.focus()
      for (const type of ['keydown', 'keypress', 'keyup']) {
        field.dispatchEvent(new KeyboardEvent(type, { key: 'Enter', code: 'Enter', keyCode: 13, which: 13, bubbles: true }))
      }
    })
  }
  document.addEventListener('focusin', (e) => {
    if (isText(e.target) && performance.now() - pressedAt < 1000) open(e.target)
  })

  // Select, from anywhere: to the box of the page, else to the search.
  function call() {
    const box = [...document.querySelectorAll('input, textarea')].find((e) => isText(e) && e.offsetParent)
    if (!box) { location.hash = '#/search'; return }
    if (document.activeElement === box) open(box)
    else box.focus()
  }

  // A, B, X, Y, L1, R1, L2, R2, Start, R3: the same keys as GameCore's browser.
  const PRESS = { 0: undefined, 1: 'cancel', 2: 'erase', 3: 'space', 4: 'previous', 5: 'next', 6: 'shift', 7: 'submit', 9: 'submit', 11: 'cycle' }
  // Linux: Stremio is WebKit there, and gives X and Y the other way round.
  if (!window.chrome) [PRESS[2], PRESS[3]] = [PRESS[3], PRESS[2]]
  const MOVE = { 12: 'up', 13: 'down', 14: 'left', 15: 'right' }
  function tick(now) {
    requestAnimationFrame(tick)
    const held = new Set()
    if (document.hasFocus()) for (const pad of real()) {
      pad.buttons.forEach((b, i) => { if (b.pressed) held.add(i) })
      const [x = 0, y = 0] = pad.axes
      if (y < -0.5) held.add(12); if (y > 0.5) held.add(13)
      if (x < -0.5) held.add(14); if (x > 0.5) held.add(15)
    }
    for (const i of held) {
      const fresh = !down.has(i)
      // Closing gives the focus back to the field: the press that closed it must
      // not open it again.
      if (fresh) { pressedAt = kb?.isOpen ? -Infinity : now; repeatAt = now + 420 }
      if (kb?.isOpen) {
        if (i in MOVE && (fresh || now >= repeatAt)) { kb.move(MOVE[i]); if (!fresh) repeatAt = now + 90 }
        else if (fresh && i in PRESS) kb.press(PRESS[i])
      } else if (fresh && i === 0 && isText(document.activeElement)) open(document.activeElement)
      else if (fresh && i === 8) call()
    }
    down = held
  }
  requestAnimationFrame(tick)
})()
