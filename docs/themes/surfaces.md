# What a theme replaces

Part of the [theme documentation](README.md); the paragraph numbers are common to its files.

## 5. The two surfaces

A theme provides **both** of these, always:

| Surface | What it is |
|---|---|
| `splash` | the boot animation |
| `shell` | the whole frontend body |

And **may** export these two:

| Surface | What it is | If you leave it out |
|---|---|---|
| `sessionBar` | the bar over a suspended game or application (SDK 5, §5f) | the host draws its own |
| `sessionMenu` | the panel the host opens on **PS ×2** (SDK 5, §5f) | the host draws its own |

Neither is listed in `provides` and neither takes part in the
all-or-nothing rule, because the host has a working one behind it. That is not
a courtesy: it is the only way back to a suspended session, and a theme that
simply forgot to draw one would leave a frozen emulator holding several
gigabytes of memory with nothing on screen able to resume or close it.

| Kept by the kernel, always |
|---|
| input bus, WebSocket, the global buttons (§6a), error boundaries, L1+R1 rescue, the *fact* that a splash runs, the *fact* that a session bar is on screen |

Picking a theme swaps the frontend, so a theme dresses all of it or none of it.
There is no per-surface fallback: half a theme — a beach dashboard behind the
stock purple splash — is the exact look this rule exists to prevent.

A themed splash draws what it likes but does not decide when booting ends: it
must call `onDone`, and the host treats the animation as over regardless after
20s.

**SDK 4 — the boot ground.** Declare in `theme.json` the colour your splash
paints first:

```json
"boot": { "background": "#F4F2ED" }
```

The shell reads it **from disk before your bundle exists** — before the backend
has answered anything — and paints it from the window's very first frame, on
the local boot screen, in the frame between that screen and the interface, and
on the interface page itself (`frontend/index.html`, before any module runs),
and on the cover the host holds under your splash. Get it wrong and the player sees
a flash of the wrong colour at every boot; leave it out and you get `#09090f`,
which is what every theme got before this existed.

Shelf declares `#F4F2ED`, the paper its splash starts on. Summer declares its
night sky: its own gradient is computed from the clock, so no constant can
match it at every hour — the sunrise rising out of a dark screen is the
intended reading rather than a flash to be hidden.

**SDK 4 — the boot contract.** Your splash receives `bootReady` as well as
`onDone`. An animation has a duration; a box being usable does not, and the two
used to be the same event: the splash ended, the dashboard appeared, and
whether there was anything on it was a matter of machine speed. So:

```js
return ({ onDone, bootReady }) => {
  const allowed = bootReady !== false      // an older host passes nothing
  // …play the animation, then hold its LAST frame…
  const leaving = useRef(0)
  useEffect(() => () => clearTimeout(leaving.current), [])
  useEffect(() => {
    if (leaving.current || !finished || !allowed) return
    setOut(true)
    leaving.current = setTimeout(onDone, FADE_MS)   // armed once
  }, [finished, allowed, onDone])
}
```

Three things in that shape are load-bearing:

* **`!== false`**, not `bootReady`. A front end older than SDK 4 passes no prop
  at all, and a splash waiting for one that never arrives is a box that never
  boots.
* **Hold the LAST frame, not the first.** The held frame is the finished
  picture — the cartridge seated, the sun up — so a box that was ready long ago
  holds it for one frame and adds nothing to the boot.
* **Arm the exit once, from a ref.** Writing it as an effect's own cleanup
  cancels the timer the effect just armed as soon as any dependency changes;
  Summer's splash did exactly that for one commit and stopped at its last frame
  for good.

`sdk.system.splashHoldMs` is **gone in SDK 4**. It held the first frame for a
fixed 4000 ms whenever the machine had booted recently, because the display
path — the X mode switch, then the TV's HDMI re-sync — is still black when the
splash mounts. The reasoning was right and the mechanism was not: a duration
measured on one box, applied to every box. A television still dark is a
television with nothing to miss; the host now waits for the interface, and
tells you.

### What is mandatory, and what is not

The all-or-nothing rule is about **surfaces**, not features. Read it as:

| | Mandatory? |
|---|---|
| `splash` and `shell` — declared in `provides` **and** exported by the module | **yes.** Miss either and the theme does not load at all |
| Which parts of the shell you override (`homeView`, `library`, `topbar`, the modals…) | **no** |
| `sessionBar` — exported only, never declared | **no.** The host draws one either way (§5f) |

So a theme that ships a splash and a shell, and overrides only the dashboard, is
a perfectly valid theme: everything it did not rewrite is the default UI,
rendered *inside the theme's own shell*. You are never mixing two frontends —
there is one tree, and you decide how much of it you author.

What that buys you is the failure mode: there is no half-loaded theme. Either
your theme runs, or the default one runs whole, and Settings → Themes tells you
which and why.

### Composing instead of rewriting

`sdk.defaults.Shell` **is** the default frontend, and it takes parts:

| Part | Replaces |
|---|---|
| `background` | a full-screen layer the shell places behind everything |
| `decor` | a full-screen layer above everything, non-interactive |
| `topbar` | clock, IP, storage, controller battery |
| `homeView` | the dashboard's **markup** (see below) |
| `homeGameOptions` | SDK 10: return `{systemId, rom, title}` for the focused home game, or `null` to open Settings; the host opens its game options panel on Options |
| `libraryView` | the game list, detail panel and metadata — **markup only**, like `homeView` |
| `homeOmit` | home-screen shortcuts you bind yourself: `'nav'` (d-pad), `'pages'` (L1/R1), `'confirm'` (✕). Take one and you own what it does — see §5g |
| `libraryOmit` | the same, for the library: `'nav'`, `'confirm'`, `'sort'` (L1/R1). The per-game options on ≡ are not omittable (§6a) |
| `screensaver` | the standby screen. The host's slideshow by default; `sdk.defaults.CrtStandby` (SDK 11) is the CRT room, see below |
| `settings` | the settings screen |
| `powerView` | the power menu's markup — the two-press confirmation, the pending lock and the failsafe stay with the host. Dress the host's with `sdk.defaults.createPowerView(sdk, { skin, layout })` (§5h) |
| `gamepadView` | the controller screen's markup — the live pad diagram arrives ready-made and bound. Dress the host's with `sdk.defaults.GamepadView` (SDK 9, §5h) |
| `toasts` | the notification stack's markup — the queue, the durations and the handover to the native HUD stay with the host |

A theme may also return an optional `ceremony` component beside `shell` and
`splash`. The host places it in a full-screen non-interactive layer above the
shell; it reads `sdk.nav.use(s => s.transition)` to draw `launch`, `resume`, or
`suspend`. The host owns the timing and stacking, so the component needs no
`z-index`.

Another optional one, `whoIsPlaying`: the start screen's dress, built with
`sdk.defaults.createWhoIsPlaying(sdk, { skin })` (§5i).

So "add snow to the dashboard" is a shell that renders `sdk.defaults.Shell` with
a `decor`, and "replace everything" is a shell that renders its own tree. Same
mechanism, effort proportional to ambition.

### Views, not screens

`homeView` and `libraryView` are those screens' *markup*, not the screens.
Paging, focus, sorting, search, launching and the d-pad bindings stay in the
host and are handed to the view as props — see
`frontend/src/components/HomeScreen/types.ts` and `LibraryScreen/types.ts`.
The library view is even given the cover-art and metadata components ready-made,
so a theme never reimplements the missing-art or 404 paths.

That seam is deliberate. When themes reimplemented navigation they drifted from
the default in ways nobody notices until a TV is involved — running off the
right of a row stopped dead instead of turning the page. **A view that cannot
navigate cannot navigate differently.** The rule the whole system rests on:
a theme changes the UI, never the behaviour.

### One feature per file

The default frontend is one file per feature and a theme should be too — see
`themes/summer`:

```
summer/
  index.js          the wiring, and nothing else
  theme.json  theme.css  preview.png  README.md
  views/            splash.js  home.js  library.js  topbar.js
                    session.js  warp.js  background.js  decor.js
  lib/              ocean.js  idle.js  sounds.js
```

The directory listing doubles as the check-list of what you still have to dress.

It splits the way the frontend does — what a screen looks like, and what it
needs to look like that — but it is flatter, and deliberately. There is no
`components/HomeScreen/` because a theme supplies only the *view* of a screen:
that folder would hold exactly one file. And there is no `hooks/`, `lib/`,
`store/` or `api/` layer at all — a quarter of the frontend's tree — because a
theme gets all of it from the SDK.

Subfolders work (they are served as-is, and relative imports resolve normally),
so a larger theme can nest further. Just remember there is no build step: the
path you write is the path the browser fetches.

### Why one surface and not nine

The first version substituted nine components inside the host's own layout, so
the theme and the default were **interleaved in one tree**. Every bug came from
that:

- a theme's background painted over the screens it had *not* replaced, because
  stacking was left to the theme's CSS;
- a themed modal never joined the modal stack, so the dashboard kept receiving
  the d-pad behind it and the cursor moved in two places at once;
- default settings pages were torn out of the `Overlay` they were written for
  and dropped into the theme's own box, which broke their layout.

One tree, one owner. The shell owns the stacking (a theme never writes a
`z-index`), and the shell registers whatever it shows as a modal — for default
and themed alike, so forgetting is not possible.

## 5b. Asking for a different dashboard grid

The dashboard is `cols × rows` cards per page — 4 × 2 unless the manifest says
otherwise:

```json
{ "id": "shelf", "home": { "cols": 8, "rows": 1 } }
{ "id": "shelf", "home": { "rows": 1, "paged": false } }
```

`"paged": false` puts the whole list on one page: no L1/R1, no boundary to walk
into, and `cols` is then derived from how many items there are rather than
declared. A number could not do that job — it would be right until the owner
installs one more system.

Absent, it is the host's grid, which is what every theme written before this
said by saying nothing. Naming only one of the two is fine; the other keeps the
host's value.

**Why this is negotiable when so little else is.** The grid is layout, and
layout is the theme's side of the line. A theme that wants one long row of big
icons cannot fake it: `HomeScreen.navigate()` walks the grid and wraps at the
row end, so a rail drawn as one continuous line would silently skip half its
contents whenever `rows > 1` — and a row that lies about where the cursor goes
is worse than a visible second row. What stays the host's is everything the
grid is walked *by*: paging, focus, wrap, the bindings.

`cols` and `rows` must be integers 1–16. Outside that they are dropped with a
warning and the host's value stands: a theme is code its owner installed, but 0
divides by zero in `pageCount` and 400 asks the host to render every system on
one page. Neither is a look; both are a broken screen. A bad value does not
take a good one down with it — `{"cols": 8, "rows": 0}` yields `cols` 8 and the
host's rows.

> A page holds `cols × rows`, so `8 × 1` keeps the 8-per-page of the default
> `4 × 2`: one row of eight instead of two rows of four, and L1/R1 behave
> exactly as before.

## 5c. Giving your launch animation time to finish

Your `libraryView` may receive `emptyHint`: draw it in place of your own words when
`totalCount` is 0. The host says there where games are added from (the web page's
address), or what a console that takes no ROM needs (PlayStation 4, Switch 2, the PC).

Your `libraryView` receives `launching`, and most themes answer it with a boot
animation. The host used to start the emulator on the same tick it raised that
flag, so the game's window arrived over the top of an animation that had barely
begun — a cartridge still going into its slot when the screen was taken.

You cannot fix that from your side: you never call the launch, you only watch
the flag. So say how long you need, and the host waits:

```json
{ "id": "shelf", "launch": { "ms": 1520 } }
```

Absent, the game starts immediately — which is what every theme did before this
existed, and what the default view still does, because it draws no ceremony and
a delay there would be dead air.

`ms` must be an integer 0–5000. Outside that it is dropped with a warning and
you get no delay: a theme is code its owner installed, but a minute of ceremony
is a console that ignores the button for a minute.

Count the whole animation, not the part you like. The value is the delay before
the game is asked to start — the emulator then takes its own time to appear, so
erring a little short costs nothing and erring long is felt as lag on every
launch.

**○ still means ○.** Waiting opens a window where the player can leave the
screen with a launch already promised. Pressing back during your animation
cancels it: the request is never sent, and the flag is cleared under you. Do
not treat `launching` going false as "the game is running".

## 5d. If you write your own settings menu, say what it opens

The settings are one screen of the host, `sdk.defaults.createSettings(sdk)`: a theme
dresses it (§17) and every page is reached. A theme may still draw a menu of its own.
Each name of `sdk.defaults.DefaultSettingsPages` opens the host's screen on the page
that holds it (`standby`, `update` and `storage` are parts of the System page;
`desktop` is the power menu).

So declare what your menu reaches:

```json
{ "id": "shelf", "settings": { "pages": ["wifi", "audio", "bluetooth", "standby",
                                         "catalog", "bios", "storage", "themes",
                                         "update", "desktop"] } }
```

The host compares that to `Object.keys(sdk.defaults.DefaultSettingsPages)` and
names anything you have left unreachable, in Settings → Themes.

**Say nothing and nothing is checked** — that is the right answer for a theme
that reuses the host's settings screen, which reaches everything by definition.
Warning about those would make the check noise, and a check that cries wolf is
how the first two got through.

Declaring the empty list is not the same as saying nothing: it means your menu
opens none of them, and you will be told so for every page.

## 5e. Check it loads before you ship it

```bash
cd frontend && npx vitest run src/themes/shippedThemes.test.ts
```

It imports every module of every theme in `themes/`, the way the browser will. `node --check` is **not**
enough, and the gap is not theoretical — it has bitten twice:

```js
html`
  <!-- `key` on this node restarts the animation -->
  <div class="hold" key=${id}>
`
```

A backtick inside an HTML comment inside an `html``` template closes the
template early. The file still parses, so `node --check` passes; the module
throws `Unexpected identifier` the moment it is loaded, and the theme is
disabled at runtime with no clue as to which line.

**So: no backticks inside HTML comments.** Write `key` instead of `` `key` ``.
The same goes for `${...}`, which is interpolation wherever it appears —
comment or not.

## 5f. The suspended session, and the bar over it — SDK 5

Pressing Home twice used to **kill** the running game. It suspends it now: the
process group is stopped, the interface comes back with the controller working,
and closing the game is a separate, deliberate action. Two accidental presses
cost an unsaved save before; they cost nothing now.

That gesture belongs to the core — `gp:guide` is in the reserved set precisely
so no theme can take the one binding that gets a player out of a game — so the
way back belongs to the core too. **The host always mounts a session bar.** A
theme exports `sessionBar` to replace the picture, never the guarantee.

### What you get

```js
const SessionBar = ({ sessions, focusIdx, active, busy, title,
                      onFocus, onResume, onClose }) => { … }

return { splash, shell, sessionBar: SessionBar }   // not in `provides`
```

| Prop | |
|---|---|
| `sessions` | the suspended sessions, oldest first. Never empty when this renders |
| `focusIdx` | which one the cursor is on |
| `active` | the bar owns the pad right now — draw your cursor from this |
| `busy` | a resume or close is in flight |
| `title(session)` | the name the library would show, not the ROM filename |
| `onResume(s)` / `onClose(s)` | act on that session, by its run number |

Each session is `{ gameKey, systemId, session, kind }`. **`kind` is `'app'` or
`'game'` — say which.** An application launches with `game_key === system_id`
and that identity is the only thing telling the two apart once the session
exists; a bar offering to close a "game" the player never started is the
interface talking about something that does not exist.

Only one game may be resident. Selecting that same game calls `foreground` and
resumes it; selecting a different game opens the host-owned “Another game is
still running” dialog. The dialog uses the same `--gc-overlay-*` variables as
settings, so themes style it without reimplementing the launch rule. Suspended
applications may still coexist with a game, hence the plural `sessions` API.

**The bar takes no buttons at all.** It is drawn over a live screen, and that
screen's ✕ belongs to that screen: an earlier version borrowed it, so one press
resumed the session *and* opened whatever tile the cursor was on. The bar is a
picture and a pointer affordance; the keys live in the menu.

### The menu — `sessionMenu`

**PS pressed twice opens it** (outside a game), and it is a real modal:
`openModal()` raises `modalDepth`, so every host screen stands down and the pad
is unambiguously the menu's. That is also what gives Close somewhere to ask
first. On a pad whose guide button never reaches the box, the power menu (Share)
leads with an *In the background* row that opens the same menu.

It used to open on L2, while something was suspended. Shelf flips its box with
L2, so one press did both. PS is the button that suspended the game, and it is
reserved (§6a): no theme can take it.

```js
const SessionMenu = ({ session, sessions, index, confirming, busy,
                       actions, actionIdx, title }) => …
return { splash, shell, sessionBar, sessionMenu: SessionMenu }
```

`actions` arrives already resolved — `{ id, label, danger?, primary?, run }` —
and `actionIdx` says which one the pad is on. Draw them and call `run` on click;
**do not bind ✕ or the d-pad yourself**, the host is already holding them.
`confirming` is true once Close has been chosen and is waiting to be confirmed.

Without this, closing a session was reachable with a pointer and nothing else,
which on a console is not reachable at all: a player could resume a session for
ever and never end one.

**You do not position this.** The host supplies the layer, fixed to the bottom
with the z-index you are not allowed to write (§6), and your markup draws
inside it — the same bargain the themed splash has.

### Driving it yourself

`sdk.session` is there when a theme wants more than the bar:

| | |
|---|---|
| `sdk.session.use()` | reactive, inside a component → `{ foreground, background }` |
| `sdk.session.get()` | snapshot, in a handler |
| `sdk.session.background()` | suspend what is on the screen |
| `sdk.session.resume(id?)` | wake one; with no id, the most recent |
| `sdk.session.close(id?)` | end one; with no id, the one on the screen |

Every rule about them is the core's. How many sessions may exist, what happens
when one is resumed while something else holds the screen, and whether a launch
is refused are not a theme's decisions — a theme making its own would be a
second answer to a question that has to have one. These calls reject with the
host's own sentence when it refuses; show it or ignore it, but do not pretend
the action worked.

**Touching any of `sdk.session` means `"api": 5` in your manifest.** The version
gate reads your sources, computes the level you actually use, and refuses the
theme if the manifest declares less — an older front end would otherwise call
it compatible and then throw on the first read.

Taking the bar as *props only* does **not** need SDK 5, and both shipped themes
deliberately stay at 4 for that reason: a front end without the lifecycle
simply never mounts the bar, and the theme keeps working. Declaring 5 for a
surface you do not call would take your theme off that box for nothing.

### One thing that is not yours

`sessionGameKey` still means **"a game owns the screen"** and still blocks the
pad. A suspended session sets it to `null` — that is what gives the interface
back to the player while the game stays alive — so anything you key off it
keeps working unchanged.

Discord is over the interface when `sdk.nav.use(s => s.discordOpen)` is true, with
the game under it suspended. The pad is blocked and your CSS and SVG animations are
paused for you. A loop of your own (`requestAnimationFrame`) or a sound should rest
on `s.sessionGameKey || s.discordOpen`.

## 5g. When your dashboard is not a grid of consoles — `homeOmit`

The home screen's cursor walks the **system grid**: the d-pad moves
`gridFocusIdx` across the systems on the page, L1/R1 turn the page, and ✕ opens
whatever the cursor is on. `homeView` is markup over that, which is the right
shape for a dashboard that IS a grid of consoles — the default one, Shelf,
Summer.

It is the wrong shape for a dashboard that is not. Orbit's home is three tabs:
a rail of recently played games, a grid of consoles, a rail of applications.
Only the middle one is the host's model. Left as it was, the host's d-pad moved
a selection nobody could see — the cursor landing on a console while the screen
showed a game — and ✕ then opened that console.

So the home bindings are droppable, the same way the library's sort is:

```js
html`<${sdk.defaults.Shell} homeView=${Home} homeOmit=${['nav', 'pages', 'confirm']} />`
```

| id | what you take |
|---|---|
| `nav` | the four d-pad directions |
| `pages` | L1 / R1 |
| `confirm` | ✕ |

**Dropped entirely, not deferred.** Both sets of handlers would otherwise fire
on the same press. And taking one means owning everything behind it: `confirm`
in particular is what opens a console (`sdk.nav.goLibrary`) and what launches an
application (`sdk.defaults.launchApp`), so a theme that takes ✕ has to do both.

Take nothing and nothing changes — this is opt-in, and the two shipped themes
whose dashboards *are* system grids take none of it.

## 5h. The power menu and the controller screen — dress, don't rewrite (SDK 9)

Both screens are **one markup each**, and a theme restyles it from its
stylesheet. That is how all three shipped themes do it; writing your own view
is still allowed, and then every prop below is yours to honour.

**Power** — `sdk.defaults.createPowerView(sdk, { skin, layout })`:

| Option | Effect |
|---|---|
| `skin` | a class on the scrim (`gcs-pwr-scrim <skin>`) your CSS keys on |
| `layout: 'row'` | rows side by side (Summer) and a ← → hint; the host moves the cursor on ← → as well as ↑ ↓, so nothing else changes |

Rows, in order: *In the background* (only while a session is suspended),
`rest` (Rest mode, where the cursor opens), `shutdown` (Turn off), `restart`,
`desktop`. Summer's row layout holds up to five tiles.

Hooks: `.gcs-pwr`, `.gcs-pwr-title`, `.gcs-pwr-list`, `.gcs-pwr-sep` (the
rule after *In the background*), `.gcs-pwr-row[data-id][data-on][data-confirm][data-dim]`,
`.gcs-pwr-icon`, `.gcs-pwr-text b/i`, `.gcs-pwr-hint`. No Cancel button: ○ closes,
and a pointer closes by clicking outside the panel.

**Controller** — `sdk.defaults.GamepadView`, handed every `gamepadView` prop:

```js
const Controller = (props) => html`<${sdk.defaults.GamepadView} ...${props} skin="my-pad" />`
```

Repaint it with CSS variables on `.<skin>.gcs-pad-scrim`. The panel's:
`--pad-scrim`, `--pad-bg`, `--pad-shadow`, `--pad-radius`, `--pad-ink`,
`--pad-muted`, `--pad-line`, `--pad-accent`, `--pad-control`, `--pad-hover`,
`--pad-ok`, `--pad-warn` (unset ones fall back to the built-in UI's). The diagram's: `--pd-body`, `--pd-body-line`, `--pd-center`,
`--pd-part`, `--pd-line`, `--pd-lit`, `--pd-lit-line`, `--pd-knob`,
`--pd-well`, `--pd-label`, `--pd-pos` (the legend's face symbol: keep it
≥ 3:1). Hooks: `.gcs-pad-*`, with `.gcs-pad[data-pads][data-state]` and
`.gcs-pad-roster > div[data-active]`. `callouts` is accepted and ignored.

The props a view gets, new in SDK 9:

| Prop | What |
|---|---|
| `pads` | every connected pad `{index, player, name, connection, battery, charging, known, raw, active}` |
| `pad` | the one being read: the last pad that did something deliberate. □ on pad 2 opens the screen on pad 2 |
| `status` | `{tone: 'ok'\|'warn', text}` — recognised, known-pads table, mapped on this box, not recognised, or raw |
| `missing` / `absent` | the sentence and the list of controls this pad lacks |
| `actions` | `{pos?, label?, keys?, action}` — what each position and key does |
| `Position` | the legend's icon: four dots, one filled (`<${Position} pos="north" />`) |

`layout`, `layoutLabel`, `glyphs` and `mappings` are still filled for views
written before SDK 9 (`layout` is always `'generic'`). The drawing is by
position, so there is no family to pick any more.

## 5i. Profiles — one name to draw, one thing to check

**Player labels.** A pad linked to a profile (the profile's page →
Controllers) is shown by that profile's name, whichever profile is active.
Wherever a theme writes a player number, it draws `sdk.players.useLabel()(n)`
instead: `"Max"` for a slot whose pad is Max's, `"P<n>"` for any other, and
`"P1"` to `"P4"` on a box without profiles. `sdk.players.label(n)` is
the one-shot read for a handler. A theme that must load on an older host guards
it: `const usePadLabel = sdk.players?.useLabel ?? (() => (n) => \`P${n}\`)`,
as the four shipped themes do in their status bars.

**The profile picture.** The shell hands a top bar `onProfile` beside
`onSettings` and `onPower`; it opens Settings straight on Profiles. Draw
`<${sdk.players.Avatar} className="my-avatar" onClick=${onProfile} />` next to
the Settings and Power buttons: the active profile's colour with its picture
or initial, and nothing at all on a box without profiles, so the bar looks as
it did. `.gcs-avatar` gives it its round shape at 40 px; size it with your
class. The four shipped themes put it at the right end of their top bar.

**Per-profile storage.** What a theme keeps for a person in `localStorage`
(favourites) is per profile: read and write it under
`sdk.players.storageKey('my-favourites')`, which is the bare key for the
primary profile (so what it had before profiles stays its own) and
`my-favourites:<id>` for another, and read it again in
`sdk.players.onChange(fn)`. Jelly and Orbit do this in `followProfiles(sdk)`.
Playtime and recents need nothing: `/api/playtime` already answers for the
active profile, and a switch sends `playtime:rekeyed`.

**"Who's using this controller?"** (2+ profiles, "Log in automatically" off,
once per interface start) is drawn by the
host over your shell, under the splash before the boot ends, so your splash
hands over straight to it, from `frontend/src/components/WhoIsPlaying.tsx`. Dress it
by returning `whoIsPlaying: sdk.defaults.createWhoIsPlaying(sdk, { skin: 'my-who' })`
with your surfaces and styling `.gcs-who.my-who` (and `.gcs-who-kb.my-who`, the
keyboard of "Add profile") in your stylesheet: the `--set-*` palette, the
background, the focus ring. When it shows, what a pick does and the pad stay
the host's; without it the host draws its own dark one. The four shipped
themes each do it in `css/who.css`. It raises `modalDepth` while it is
up, so a theme that already pauses its pad handlers on `modalDepth` (§5f) needs
nothing.

**Settings → Profiles** is the tenth category of the shared settings screen
(`frontend/src/settings/profiles.js`), drawn with the same `gcs-row2` rows as
System; a round `.gcs-row2-badge` carries each profile's picture or initial on
its colour. Each profile row is a `choice` row: Select and Edit (Edit only for
the profile playing), ←/→ between them, the one ✕ presses ringed
(`.gcs-choice .gcs-act[data-pick="1"]`). A theme that styles `.gcs-act` styles
them already.
It is not a `DefaultSettingsPages` id, so `settings.pages` in `theme.json` does
not change. Check one thing: a stylesheet that keys the rail by position
(`.gcs-set-row:nth-child(n)`) needs a tenth entry, and the rail has to fit ten
rows at 1080p. Jelly 1.4.4 does both.

## 17. Shared code between themes

The settings screen and the power menu are the host's (`frontend/src/settings/`),
reached as `sdk.defaults.createSettings` and `sdk.defaults.createPowerView`. They
carry **no colour**: every class is `gcs-*`, and each theme paints them, so the
same screen comes out paper-and-teal under Shelf and sea-glass-and-mandarin
under Summer.

If you want a different settings screen, pass your own page through
`createSettings(sdk, { inline: { wifi: MyWifiPage } })`, or write your own menu
from scratch.

Its third argument switches on the parts a theme's own design needs, and
leaving them out draws the rail the built-in UI and Summer have always had:

| Part | What it does | Who uses it |
|---|---|---|
| `Background` | your Home background **component**, drawn as the screen's first layer; the screen goes transparent over it | Orbit (`backdrop.Background`), Shelf (the wall) |
| `layout: 'index'` | a category list that opens one page at a time; ○ walks back up a level | Orbit |
| `pager: true` | L1/R1 change category whenever no dialog is open; the page names its place | Shelf |
| `detail: 'dialog' \| 'inline'` | a network's or a device's detail in a dialog, or beside the list; Bluetooth is the same two-column page (Paired / Nearby, with Forget) in every layout | Orbit |
| `skin`, `TopBar` | a class for your palette; your top bar above the screen | both |

Pass the component, not a copy of its CSS. Two definitions of one wall is how
the Home and Settings wallpapers drifted apart once already.

Every dialog on that screen owns the pad while it is up — the rail, the page
and L1/R1 stand down — and ignores a confirm that arrives within 350 ms of it
opening, so a held or auto-repeated press cannot open a confirmation and answer
it.
