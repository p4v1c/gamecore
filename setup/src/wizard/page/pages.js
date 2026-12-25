// The questions, one page each.
import { answers, ask, choose, complain, h, isConsole, isWindows, quit, sheet, show, state } from './wizard.js'


const value = key => state.values[key] ?? ''
const isOn = key => value(key) === '1'

/** Draws the page again where it was: a choice changes what is under it. */
function redraw() {
  const page = document.getElementById('page')
  const [scroll, index] = [page.scrollTop, [...page.querySelectorAll('button, input')].indexOf(document.activeElement)]
  show()
  page.scrollTop = scroll
  ;[...page.querySelectorAll('button, input')][index]?.focus()
}

function choice(role, isChecked, words, small, onclick, className = '') {
  return h('button', { className: `choice ${className}`, onclick, attributes: { role, 'aria-checked': isChecked } },
    h('span', {}, words, small && h('small', {}, small)))
}

const tick = (key, words, small) => choice('checkbox', isOn(key), words, small, () => {
  state.values[key] = isOn(key) ? '0' : '1'
  redraw()
})

function field(words, { read, write, type = 'text', hint = '', small = '', button = null, readOnly = false }) {
  const input = h('input', { type, value: read(), placeholder: hint, spellcheck: false, autocomplete: 'off', readOnly,
    oninput: event => write(event.target.value) })
  return h('div', { className: 'field' }, h('span', {}, words),
    button ? h('div', { className: 'with-button' }, input, button) : input, small && h('small', {}, small))
}

const setting = (key, words, more = {}) => field(words, { read: () => value(key), write: text => { state.values[key] = text }, ...more })

/** Goes through the folders of the PC: nobody types a path with a pad. */
async function pickFolder(title, start, take) {
  const list = h('div', { className: 'list' })
  const where = h('p', {}, h('code', {}))
  let here = ''
  const close = sheet(title, [where, list], [
    ['Use this folder', () => { if (here) { take(here); close(); redraw() } }, 'main'],
    ['Cancel', () => close()],
  ])
  const open = async path => {
    const found = await ask(`folders?path=${encodeURIComponent(path)}`)
    if (found.problem && path === start) return open('')
    here = found.path
    where.firstChild.textContent = found.problem ?? (here || 'Choose a disk')
    list.replaceChildren(
      ...(found.parent === null ? [] : [h('button', { onclick: () => open(found.parent === here ? '' : found.parent) }, 'Up one folder')]),
      ...found.folders.map(folder => h('button', { onclick: () => open(folder.path) }, folder.name)))
    list.querySelector('button')?.focus()
  }
  await open(start)
}

const browse = (key, title) => h('button', { onclick: () => pickFolder(title, value(key), path => { state.values[key] = path }) }, 'Browse')

const AS_CONSOLE = {
  linux: [
    'It starts straight into GameCore and signs in by itself. The desktop is one choice away: Return to desktop, in the Power menu.',
    'Its power button puts it to sleep, and it wakes up without asking for a password.',
    'Phones and PCs on your home network reach its web page, behind a password, to send games to it.',
  ],
  windows: [
    'It starts straight into GameCore and signs in by itself. The Windows desktop is one choice away: Return to desktop, in the Power menu.',
    'Its power button puts it to sleep, and it wakes up without asking for a password.',
    'Windows keeps off the screen: no logo at boot, no lock screen, and updates restart the PC between 2:00 and 8:00 only.',
    'Phones and PCs on your home network reach its web page, behind a password, to send games to it.',
  ],
}
const AS_APPLICATION = [
  'GameCore is a program: open it from the desktop or the menu, close it from its Power menu.',
  'Nothing of it runs before you open it, nor after you close it.',
  'The sign-in, the desktop, the lock screen and the power settings of this PC stay as they are.',
]

const welcome = {
  name: 'Welcome',
  title: 'Install GameCore',
  draw: () => [
    h('p', {}, state.pc.is_again
      ? 'GameCore is already on this PC. Change what you want; your games and saves stay.'
      : 'What is this PC for? Opening this installer again changes from one to the other.'),
    choice('radio', isConsole(), 'A console', 'It lives under the TV and starts straight into GameCore', () => { state.values.CONSOLE_MODE = '1'; redraw() }),
    choice('radio', !isConsole(), 'A PC that does other things too', 'GameCore is one of its programs', () => { state.values.CONSOLE_MODE = '0'; redraw() }),
    h('ul', {}, (isConsole() ? AS_CONSOLE[state.pc.system] : AS_APPLICATION).map(line => h('li', {}, line))),
    h('p', {}, 'Uninstalling GameCore puts all of this back and keeps your games.'),
  ],
}

/** The answer of the PC about this very password. */
let checkedPassword = null

const system = {
  name: 'System',
  title: 'This PC',
  draw: () => [
    setting('USER_NAME', 'Account GameCore runs in', { readOnly: isWindows() || state.pc.is_again }),
    isConsole() && isWindows() && field('Windows password of this account', {
      type: 'password', hint: 'The password, not the PIN. Leave empty if it has none.',
      small: 'Windows needs it to sign in by itself. It is kept by Windows, not by GameCore.',
      read: () => state.logonPassword, write: text => { state.logonPassword = text },
    }),
    setting('GAMECORE_DATA', 'Folder of your games, saves and covers', { button: browse('GAMECORE_DATA', 'Folder of your games') }),
    h('div', { className: 'pair' },
      field('Web password', {
        type: 'password', hint: state.pc.has_web_password ? 'Leave empty to keep the present one' : '',
        read: () => state.webPassword, write: text => { state.webPassword = text },
      }),
      field('The same again', { type: 'password', read: () => state.webPasswordAgain, write: text => { state.webPasswordAgain = text } })),
    isWindows() && tick('TRUST_NETWORK', 'This is my home network', 'Phones and PCs on it may open the web page of GameCore'),
    isConsole() && tick('SSH', 'Remote access with SSH', 'For repairs from another PC, with the password of this account'),
    h('div', { className: 'pair' },
      setting('GAMECORE_PATH', 'Program folder', { readOnly: state.pc.is_again }),
      setting('WEB_PORT', 'Port of the server')),
  ].filter(Boolean),
  async leave() {
    if (state.webPassword !== state.webPasswordAgain) return refuse('The two web passwords are not the same.')
    const { problem } = await ask('check', answers())
    if (problem) return refuse(problem)
    return !isConsole() || !isWindows() || checkLogon()
  },
}

function refuse(text) {
  complain(text)
  return false
}

async function checkLogon() {
  if (checkedPassword === state.logonPassword) return true
  state.values.AUTOLOGON = '1'
  const player = value('USER_NAME')
  const { answer } = await ask('logon-password', { player, password: state.logonPassword })
  if (answer !== 'good') {
    const why = answer === 'wrong'
      ? `This is not the Windows password of ${player}. A PIN does not work here. For a Microsoft account, it is the password of its e-mail address.`
      : 'Windows could not check this password.'
    const words = ['Type it again', 'Install without it']
    const chosen = await choose('Automatic sign-in', `${why} Without automatic sign-in, Windows asks for the password at each start, before GameCore.`, words)
    if (chosen === words[0]) {
      document.querySelector('#page input[type=password]').focus()
      return false
    }
    state.values.AUTOLOGON = '0'
  }
  checkedPassword = state.logonPassword
  return true
}

const LOCKS = {
  threatsettings: 'Only you can switch Defender off. Open Windows Security, then switch two things off: first Tamper Protection, near the bottom, then Real-time protection, at the top.',
  smartapp: 'One more switch, Smart App Control: it blocks the programs Windows does not know, GameCore and most emulators among them. Open Windows Security, then choose Off.',
}
/** The switch Windows holds on to. */
let lock = null

const type = {
  name: 'Install type',
  title: 'What to install',
  draw: () => [
    choice('radio', value('MODE') === 'full', 'Everything (recommended)', 'GameCore, its emulators with their settings, and living-room apps', () => setMode('full')),
    choice('radio', value('MODE') === 'minimal', 'GameCore alone', 'No emulator and no application', () => setMode('minimal')),
    isWindows() && isConsole() && tick('DEFENDER_OFF', 'Turn Microsoft Defender off', 'It reads every file of every game as it opens. Nothing then checks what you download: leave it on if this PC is more than a console.'),
    lock && asksDefender() && h('p', {}, `${LOCKS[lock]} This page notices by itself.`),
    lock && asksDefender() && h('div', { className: 'row' }, h('button', { onclick: () => ask('defender', {}) }, 'Open Windows Security')),
  ].filter(Boolean),
  async leave() {
    if (!asksDefender()) return true
    await lookAtDefender()
    return lock ? refuse('Windows still holds Defender on. Switch it off as said below, or leave Defender on.') : true
  },
  follow: () => { if (asksDefender()) lookAtDefender() },
}

const asksDefender = () => isWindows() && isConsole() && isOn('DEFENDER_OFF')

async function lookAtDefender() {
  const found = (await ask('defender')).lock
  if (found === lock) return
  lock = found
  if (document.querySelector('h1').textContent === type.title) redraw()
}

function setMode(mode) {
  if (mode === 'full' && value('MODE') === 'minimal') for (const key of ['EMULATORS', 'APPS']) state.values[key] = 'all'
  state.values.MODE = mode
  redraw()
}

const names = key => value(key).split(' ').filter(name => name && name !== 'none')

/** A list to choose from: `all`, `none`, or the names. */
function picks(key, offered) {
  const isPicked = id => value(key) === 'all' || names(key).includes(id)
  const set = ids => {
    state.values[key] = ids.length === offered.length ? 'all' : ids.join(' ') || 'none'
    redraw()
  }
  const ids = offered.map(one => one.id)
  return [
    h('div', { className: 'row' }, h('button', { onclick: () => set(ids) }, 'Select all'), h('button', { onclick: () => set([]) }, 'Select none')),
    h('div', { className: 'columns' }, offered.map(({ id, label }) =>
      choice('checkbox', isPicked(id), label, '', () => set(ids.filter(one => (one === id ? !isPicked(id) : isPicked(one))))))),
  ]
}

function packs(name, title, kind, key, words) {
  return {
    name,
    title,
    draw() {
      if (value('MODE') === 'minimal') return [h('p', {}, 'Skipped: you chose GameCore alone.')]
      const offered = state.pc.packs.filter(pack => pack.kind === kind)
      const text = h('p', {}, state.pc.is_again ? 'Choose what you want to add. Taking one off this list removes nothing.' : words)
      if (offered.length) return [text, ...picks(key, offered)]
      if (state.pc.packs.length) return [h('p', {}, 'This version of GameCore has none yet.')]
      return [
        h('p', {}, 'The list cannot be shown now. You can choose one by one later, in Settings, Emulators & apps.'),
        choice('radio', value(key) !== 'none', 'All of them', '', () => { state.values[key] = 'all'; redraw() }),
        choice('radio', value(key) === 'none', 'None now', '', () => { state.values[key] = 'none'; redraw() }),
      ]
    },
  }
}

const emulators = packs('Emulators', 'Emulators', 'emulator', 'EMULATORS', 'Each one comes from its own project and is downloaded during the install.')
const applications = packs('Applications', 'Living-room applications', 'app', 'APPS', 'Shown beside your consoles. One you leave out is neither installed nor shown.')

let addonList = null
const addons = {
  name: 'Addons',
  title: 'Addons',
  draw() {
    if (!addonList) {
      state.addons
        .catch(error => ({ addons: [], warning: error.message }))
        .then(found => {
          addonList = found
          if (!state.pc.is_again) state.values.ADDONS = found.addons.filter(one => one.default).map(one => one.name).join(' ') || 'none'
          if (document.querySelector('h1').textContent === addons.title) show()
        })
      return [h('p', {}, 'Looking for the addons...')]
    }
    const chosen = names('ADDONS')
    const isPicked = name => value('ADDONS') === 'all' || chosen.includes(name)
    const all = addonList.addons
    return [
      h('p', {}, 'Web pages for the phones and PCs of your home. To add one later, open this installer again.'),
      addonList.warning && h('p', {}, `${addonList.warning} These are the known ones.`),
      ...all.map(({ name, label, description }) => choice('checkbox', isPicked(name), label, description, () => {
        state.values.ADDONS = all.map(one => one.name).filter(one => (one === name ? !isPicked(name) : isPicked(one))).join(' ') || 'none'
        redraw()
      })),
    ].filter(Boolean)
  },
}

const bios = {
  name: 'BIOS files',
  title: 'BIOS files',
  draw: () => [
    h('p', {}, 'Some consoles need files from the real one: BIOS, firmware, keys. Choose the folder where you keep them, a USB stick for instance: GameCore copies them and puts each one in its place. You can do it later.'),
    setting('BIOS_SOURCE', 'Folder of your BIOS files', { hint: 'None', button: browse('BIOS_SOURCE', 'Folder of your BIOS files') }),
    value('BIOS_SOURCE') && h('div', { className: 'row' }, h('button', { onclick: () => { state.values.BIOS_SOURCE = ''; redraw() } }, 'Choose none')),
  ].filter(Boolean),
}

const keys = {
  name: 'Cover accounts',
  title: 'Accounts for covers',
  draw: () => [
    h('p', {}, state.pc.is_again ? 'Leave a field empty to keep what this PC has.' : 'All optional: covers are found without them. You can add them later in Settings.'),
    setting('TGDB_API_KEY', 'TheGamesDB, API key', { type: 'password' }),
    h('div', { className: 'pair' },
      setting('SS_USER', 'ScreenScraper, member name', { small: 'Your account on screenscraper.fr' }),
      setting('SS_PASSWORD', 'ScreenScraper, member password', { type: 'password' }),
      setting('SS_DEV_ID', 'ScreenScraper, developer name', { small: 'Asked for on their forum' }),
      setting('SS_DEV_PASSWORD', 'ScreenScraper, developer password', { type: 'password' })),
  ],
}

/** What will be there. A pack that another version had and this one has not is not. */
function listed(key, kind) {
  if (value('MODE') === 'minimal') return 'none'
  const { packs } = state.pc
  if (!packs.length) return value(key)
  const offered = packs.filter(pack => pack.kind === kind)
  if (value(key) === 'all') return offered.length ? 'all' : 'none'
  return offered.filter(({ id }) => names(key).includes(id)).map(({ label }) => label).join(', ') || 'none'
}

const summary = {
  name: 'Summary',
  title: 'Ready to install',
  next: 'Install',
  draw() {
    const rows = [
      ['GameCore', state.pc.version],
      ['This PC', isConsole() ? 'a console: it starts into GameCore'
        : state.pc.was_console ? 'not a console any more: what GameCore changed is put back' : 'GameCore is one of its programs'],
      ['Account', value('USER_NAME')],
      isConsole() && isWindows() && ['Automatic sign-in', isOn('AUTOLOGON') ? 'yes' : 'no: Windows asks for the password at each start'],
      ['Games folder', value('GAMECORE_DATA')],
      ['Program folder', value('GAMECORE_PATH')],
      ['Web password', state.webPassword ? 'the one you typed' : 'as before'],
      isWindows() && ['Home network', isOn('TRUST_NETWORK') ? 'yes' : 'no: phones may not reach GameCore'],
      isWindows() && isConsole() && ['Microsoft Defender', isOn('DEFENDER_OFF') ? 'off' : 'stays on'],
      ['Emulators', listed('EMULATORS', 'emulator')],
      ['Applications', listed('APPS', 'app')],
      ['Addons', value('ADDONS') === 'all' ? 'all' : names('ADDONS').join(', ') || 'none'],
      ['BIOS files', value('BIOS_SOURCE') || 'none'],
    ].filter(Boolean)
    return [
      h('p', {}, 'Nothing has been changed yet.'),
      h('table', {}, h('tbody', {}, rows.map(([name, text]) => h('tr', {}, h('th', {}, name), h('td', {}, text))))),
    ]
  },
  async leave() {
    const { problem } = await ask('check', answers())
    if (problem) return refuse(problem)
    await start()
    return true
  },
}

async function start() {
  state.run = null
  await ask('install', answers())
}

const PROBLEMS_SHOWN = 4
let isLogShown = false
let drawn = null

const install = {
  name: 'Install',
  title: 'Installing GameCore',
  next: null,
  draw() {
    drawn = null
    return [h('div', { id: 'ending' }), h('progress', { max: 100, value: 0 }), h('p', { id: 'step' }, 'Starting'),
      h('div', { id: 'problems' }),
      h('div', { className: 'row', id: 'after' }, h('button', { onclick: toggleLog, id: 'toggle' }, 'Show the details')),
      h('pre', { hidden: !isLogShown })]
  },
  follow(run) {
    const find = selector => document.querySelector(selector)
    const bar = find('progress')
    // The first step may upgrade the whole system. Without a value the bar moves by itself.
    if (run.is_running && !run.percent) bar.removeAttribute('value')
    else bar.value = run.outcome && run.outcome !== 'failed' ? 100 : run.percent
    find('#step').textContent = run.is_running ? run.step : ''
    const log = find('pre')
    // Somebody who scrolled up is reading.
    const isAtEnd = log.scrollTop + log.clientHeight >= log.scrollHeight - 40
    log.textContent = run.log.join('\n')
    if (isAtEnd) log.scrollTop = log.scrollHeight
    const problems = run.problems.map(({ step, text }) => (step ? `${step}: ${text}` : text))
    const more = problems.length - PROBLEMS_SHOWN
    find('#problems').replaceChildren(problems.length ? h('ul', {},
      problems.slice(0, PROBLEMS_SHOWN).map(text => h('li', {}, text.length > 240 ? `${text.slice(0, 239)}…` : text)),
      more > 0 && h('li', {}, `${more} more, in the details`)) : '')
    if (run.is_running || !run.outcome || drawn === run.outcome) return
    drawn = run.outcome
    ending(run)
  },
}

function toggleLog() {
  isLogShown = !isLogShown
  document.querySelector('pre').hidden = !isLogShown
  document.querySelector('#toggle').textContent = isLogShown ? 'Hide the details' : 'Show the details'
}

function ending(run) {
  const isGood = run.outcome !== 'failed'
  const needsRestart = isGood && (isConsole() || state.pc.was_console)
  document.querySelector('h1').textContent = isGood ? 'GameCore is installed' : 'GameCore is not installed'
  const opens = isConsole() ? 'Restart the PC: GameCore starts by itself on the TV.'
    : `${needsRestart ? 'Restart the PC, then open' : 'Open'} GameCore from the desktop or the menu.`
  const games = run.address
    ? h('p', {}, 'To add games, open ', h('code', {}, run.address), ' on a phone or a PC at home, with the web password. The first time, its browser says that the connection is not private: continue.')
    : h('p', {}, 'Games go in ', h('code', {}, `${value('GAMECORE_DATA')}${isWindows() ? '\\' : '/'}emu`), ', one folder for each console.')
  document.getElementById('ending').replaceChildren(...(isGood
    ? [h('p', {}, opens), games, run.outcome === 'without-an-extra' ? h('p', {}, 'Something was left out. Trying again is safe:') : '']
    : [h('p', { className: 'problem' }, 'Something went wrong. Trying again is safe: it keeps what is already in place.')]))
  const again = async () => {
    await start()
    show()
  }
  document.getElementById('after').prepend(...[
    needsRestart && h('button', { className: 'main', onclick: restart }, 'Restart now'),
    run.outcome !== 'complete' && h('button', { className: isGood ? '' : 'main', onclick: again }, 'Try again'),
    h('button', { className: needsRestart || !isGood ? '' : 'main', onclick: quit }, needsRestart ? 'Restart later' : 'Close'),
  ].filter(Boolean))
  if (!isGood && !isLogShown) toggleLog()
  document.querySelector('#after button').focus()
}

async function restart() {
  const { problem } = await ask('restart', {})
  if (problem) complain(problem)
}

export const PAGES = [welcome, system, type, emulators, applications, addons, bios, keys, summary, install]
