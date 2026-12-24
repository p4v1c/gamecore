# What a theme can do

Part of the [theme documentation](README.md); the paragraph numbers are common to its files.

## 6. What a theme can do

The whole surface, in one table. Everything marked **no** is a deliberate line,
not a gap waiting to be filled — the reasons are in §11.

| | |
|---|---|
| **Redraw every screen** | yes — dashboard, library, top bar, settings menu, theme picker, power menu, controller screen, screensaver, boot animation |
| **Paint behind and in front** | yes — `background` and `decor` are full-screen layers the shell places for you |
| **Ship a stylesheet** | yes, and it is the only place in GameCore where CSS works: the default UI styles itself inline |
| **Restyle the screens it did *not* rewrite** | yes — the Wi-Fi, Bluetooth, audio and update pages read `--gc-overlay-*` and `--gc-accent*` (§7) |
| **Read the box's real data** | yes — systems, games, playtime, metadata, cover art, storage, network, controllers and their battery, through `sdk.api` |
| **Draw something other than the jacket** | yes — 3D box, clear logo, gameplay screenshot, title screen, ready-made mix, trailer, 54 types in all (§7.1) |
| **React to what happens** | yes — `sdk.system.onWsEvent` for standby, ROM uploads, controller connect/disconnect, battery, theme changes |
| **Draw the notifications** | yes — `toasts` is a part like any other. What each one *says* and how long it stays is the host's |
| **Make the pad buzz** | yes — declare a `rumble` table and the bus fires it (§13b). Nothing vibrates unless a theme asks |
| **Read input** | yes — `sdk.input.onGp` for every pad event, `useGamepadState()` for the raw 60 fps state (that is how a live pad diagram works) |
| **Know where the player is** | yes — `sdk.nav.use()` inside a component, `sdk.nav.get()` in a handler |
| **Move the player** | yes — `goHome`, `goLibrary`, `setGridFocus`, `setGridPage` |
| **Make sound** | yes — `sdk.system.getAudioContext()` for its own synthesis (Summer's surf), `sdk.system.playSound()` for the host's set, `sdk.system.sound` to respect the player's setting |
| **Ship assets** | yes — anything in the theme folder, resolved with `sdk.system.asset('…')` |
| **Change the five UI sounds** | yes — declare them in `sounds` and the bus plays yours instead (§13). What stays the host's is *when* they fire |
| **Change how a screen behaves** | **no** — paging, focus, sorting, search, launching, the shutdown confirmation. It supplies the markup, the host keeps the decisions |
| **Write a `z-index`** | **no** — the shell owns stacking. This is what let the first version paint over screens it had not replaced |
| **Skip the boot animation** | **no** — a theme draws its own, but `onDone` is the host's and a 20s watchdog sits behind it |
| **Take the global buttons** | **no** — PS, ≡ and Share are the host's on every screen (§6a) |
| **Take the rescue combo** | **no** — L1 + R1 held 2s forces the default theme, from anywhere |
| **Remove itself from the picker** | **no** — Settings → Themes is always reachable, so a theme can always be left |
| **Reach the network or the DOM outside its tree** | **no** — see §11 |

## 6a. The host's buttons, and the theme's

A button does one thing per screen. The host's global actions sit on buttons no
theme can bind, so a theme cannot run a second action on the same press, and
`homeOmit` / `libraryOmit` have no id that reaches them.

| Button | Event | Owner | Does |
|---|---|---|---|
| PS / Guide ×2 | `gp:guide` | host, reserved | in a game: suspend it. In the menu: the session menu (§5f), or home when nothing is suspended |
| Options / Start (≡) | `gp:menu` | host, reserved | on a library game or a focused home game supplied by `homeGameOptions`: that game's options (per-game emulator settings). Otherwise: Settings |
| Share / Select | `gp:power` | host, reserved | the power menu, which lists suspended sessions first |
| □ | `gp:x` | host | the controller screen |
| △ | `gp:y` | host | search, in the library |
| L1 / R1 | `gp:l1` `gp:r1` | host, omittable | pages at home, sort in the library (`homeOmit: 'pages'`, `libraryOmit: 'sort'`) |
| L2 / R2 | `gp:l2` `gp:r2` | **theme** | nothing from the host. Shelf turns the box (L2) and restacks (R2) |

`sdk.input.onGp` refuses the three reserved events with a console warning and
they are absent from `sdk.input.events`. Advertise the host's buttons in your
hints with `<PadKey k="Options" />` and `<PadKey k="PS ×2" />`.

Why: the per-game options were on R2 and sessions on L2. Shelf binds both, so
it dropped the options (no bezel picker on Shelf at all) and L2 flipped the box
*and* opened the session menu. SDK 8 moved them and reserved the buttons.

## 7. The SDK

The module receives **one argument**. It imports nothing from the host, so
there is no import map to maintain and only one React instance exists.

| Namespace | Contents | Detail |
|---|---|---|
| `sdk.ui` | `html` (tagged template), `React`, `useState`, `useEffect`, `useRef`, `useMemo`, `useCallback`, `motion`, `AnimatePresence` | `motion` and `AnimatePresence` are fetched at the first read (§2): read them on the first line of the factory (which then runs twice) or in a component, never in a handler |
| `sdk.api` | `systems`, `games`, `metadata`, `media`, `playtime`, `sysinfo`, `standby`, `update`, `wifi`, `audio`, `bluetooth` | the signatures are in `frontend/src/api/`. Two calls spare a theme one request per console: `systems.list()` gives `gameCount` on each console, and `games.all()` gives every game with its `system_id` |
| `sdk.nav` | `use(selector)` for a reactive read inside a component, `get()` for a snapshot in a handler, plus `goHome`, `goLibrary`, `setGridFocus`, `setGridPage`, `setSelectedGameIdx`, `openModal`, `closeModal` | [store](../architecture/frontend.md) |
| `sdk.input` | `onGp(event, handler)`, `useGamepadState()`, `GP_BTN`, `events`, `rumble(pattern)`, `haptics` (read-only `enabled`) | [pad bus](../architecture/frontend.md) |
| `sdk.session` | `use()` reactive, `get()` snapshot, `background()`, `resume(id?)`, `close(id?)` | **SDK 5.** Suspending and resuming a game or application — §5f. Touching any of it means declaring `"api": 5` |
| `sdk.system` | `onWsEvent`, `playSound`, `getAudioContext`, `sound` (read-only `enabled` / `volume`), `gamecore`, `platform`, `asset(path)` | `asset()` resolves a path inside the theme folder. `platform` is `'linux'` or `'windows'` (`''` if nothing says it): choose a sentence with it, never a feature. `splashHoldMs` was here and is gone in SDK 4 — the splash is told when the interface is ready instead of being told how long to wait (§8) |
| `sdk.format` | `gameName`, `time`, `date`, `hexToRgb`, `systemColor`, `playedAgo` (SDK 12) | how the rest of the UI renders the box's data. Reimplementing these does not fail, it *drifts* |
| `sdk.themes` | `list()`, `select(id \| null)` | so a theme can dress its own theme picker. `select()` is the host's: it clears safe mode, resets the crash count and reloads the frontend |
| `sdk.defaults` | `Shell` (the default frontend, takes parts), every screen, `DefaultSettingsPages`, `SettingsOverlay`, `Label`, `BackBar`, `DefaultKeyboard`, `launchApp` | compose instead of rewrite. `SettingsOverlay`, `Label` and `BackBar` are the chrome to build a page of your own that matches them |

**SDK 6** adds three things a theme that draws its own library grid needs
together: `onOpenSearch` and `onOpenOptions` on `libraryView` — the routes to
the host's search keyboard and per-game options, for a theme that draws its
own buttons for them —
and `__all__` as a system id, the cross-console library. Touching any of them
means `"api": 6`: on an older host the first two are `undefined` and the
theme's own buttons throw, and `__all__` is a console that does not exist, so
the screen renders empty and the tab looks broken rather than bare.

SDK 7 adds `sdk.defaults.launchGame({systemId, path, gameKey})` for a ROM
already listed by `sdk.api.games.list`. It plays the theme's launch handover,
preserves navigation and selection, guards repeated calls, and sets
`transition: 'launch'` while the request is pending. The returned promise
rejects on failure so the view can display the error. Declare `"api": 7`
when using it. The host waits for the validated `launch.ms` duration before
contacting the backend, just as it does from Library. Without a declared
duration the request is immediate. The theme API preserves the manifest's
`launch: {ms: number}` shape; an absent or invalid duration is `null`.

SDK 9 adds `sdk.defaults.GamepadView` and the roster props of `gamepadView`
(§5h). A theme that dresses `GamepadView` renders nothing on an older host, so
it declares `"api": 9`.

SDK 10 adds `homeGameOptions` to `sdk.defaults.Shell`. Themes using it declare
`"api": 10`; the host keeps the game options panel and modal controls.

SDK 11 adds `sdk.defaults.CrtStandby`, the CRT standby: a rendered room at
night whose TV plays the library's game clips (`GET /api/standby/videos`) and
lights the room with their colour. Pass it as the Shell's `screensaver`:

```js
const Standby = sdk.defaults.CrtStandby
  ? () => html`<${sdk.defaults.CrtStandby} skin="my-standby" favourites=${() => keys} />`
  : undefined   // an older host keeps its slideshow
```

`skin` is a class on the root; set the caption's `--crt-cap-font`, `-bg`,
`-ink`, `-ink-2`, `-ink-3`, `-radius` and `-shadow` on it (Orbit:
`css/standby.css`, Shelf: a paper label). `favourites` returns
`system_id:filename` keys that come up more often. Feature-detect it as above
rather than declaring `"api": 11`: a theme that requires it would drop to safe
mode on an older host instead of keeping the slideshow.

SDK 12 adds two helpers for a theme that draws its own standby instead of
`CrtStandby`: `sdk.defaults.useLocalWake(stage)`, the mouse/key wake the
host's standbys use (call it with `sdk.nav.use(s => s.standby)`; pads are
woken by the host), and `sdk.format.playedAgo(lastPlayed, now)`, the CRT
caption's "played 3 days ago" (null when never played). Jelly's standby
(`themes/jelly/views/standby/`) uses both and feature-detects them
like `CrtStandby`: on an older host it returns no `screensaver` and the
slideshow stays.

SDK 8 removes things rather than adding them: `gp:menu` and `gp:power` from
`sdk.input` (reserved, §6a) and `'options'` from `libraryOmit`. No theme needs
to declare `"api": 8`; a theme that bound either event just stops receiving it.

This table is a guide: `sdk.defaults` is the whole of `frontend/src/components/defaults.tsx`,
and `Object.keys(sdk.defaults)` lists it at runtime.

`modalDepth` and `powerPending` are readable through `get()` but there is no
setter: they are the core's focus and shutdown locks.

`sdk.input.onGp` refuses `gp:guide`, `gp:menu` and `gp:power` — the host's
global buttons, §6a.

`sdk.defaults` is what makes "add a Santa on top of the existing dashboard" as
cheap as "rewrite everything" — override `homeView`, render the default inside it,
add your layer.

### 7.0 Pictures of a console — `system.art`

A theme does not ship console photos. Each pack does, in
`catalog/<id>/art/<name>.<ext>`, and every row of `sdk.api.systems.list()`
carries them as `art: { name: url }`. The name says what the picture is
(`console` is the hardware photo, the only one every console pack has); the
theme picks the name it wants and falls back when a pack has none:

```js
const photo = system.art?.console || logoOf(system)
```

Changing a photo is changing that one file in the pack: no theme to edit, and
every theme picks it up. An operator replaces one on a box without touching
the release by dropping `assets/art/<id>/console.png` (it wins, and updates
leave it alone). Orbit and Jelly read `art.console`; neither carries a copy.

### 7.1 Artwork other than the jacket

The default library draws a flat box front, because that is what every game has.
A theme is not tied to it: a game carries up to 54 media types, and any of them
can be the thing your library is built on.

Two ways in, and the first one covers most themes:

```js
// The Cover component you already receive takes an optional type.
html`<${Cover} filename=${game.filename} systemId=${systemId}
               color=${color} type="box-3d" />`
```

Leave `type` out and it draws the jacket from `/api/covers` exactly as before —
same URL, same cache, same fallback. Pass one and it draws that instead, falling
back to the jacket when this particular game does not have it. That fallback is
the point: the 3D box is a rarer artwork than the flat scan, and a theme built
on it would otherwise show a hole for every game nobody photographed in
perspective.

```js
// Or ask what a game actually has, and decide.
const index = await sdk.api.media.list(systemId, game.filename)
// index.media = { "box-3d": { category: "box", kind: "image",
//                             region: "wor", cached: true }, … }
const hero = index.media['mix-rbv2'] ? 'mix-rbv2' : 'box-front'
const src  = sdk.api.media.url(systemId, game.filename, hero)
```

The types worth knowing, by `category`:

| Category | Useful slugs | What it gives you |
|---|---|---|
| `box` | `box-front` `box-back` `box-3d` `box-spine` | the jacket, and **the box in perspective** — transparent background, irregular ratio, so do not force it into a fixed-ratio frame |
| `logo` | `clear-logo` `clear-logo-hd` | the game's logo cut out on transparency — what a title over a background wants |
| `screenshot` | `screenshot-gameplay` `screenshot-game-title` | in-game capture, title screen |
| `mix` | `mix-rbv2` `mix-rbv1` | **ready-made compositions** (box + screenshot + logo) built for TV grids. Often the best single image to show, and the cheapest way to look designed |
| `video` | `video-normalized` `video` | trailer or gameplay clip, ~15 MB `.mp4`. `video-normalized` is the better default: consistent format and loudness |
| `artwork` | `fanart-background` `square` | wallpapers, square thumbnail |
| `marquee`, `icon`, `bezel`, `document`, `theme`, `pinball` | | banners, list pictograms, 4:3 side fillers, the `.pdf` manual, Hyperspin themes, virtual pinball art |

Three things to design around:

- **Nothing exists for every game.** `available: false` on the index means the
  box has no ScreenScraper account and no offline index — not that the game is
  unknown. Draw the jacket and move on; do not show an error.
- **The first display of a type costs a round trip.** Media are fetched on
  demand, so `cached: false` means one download. On a slow link, prefer a type
  the index reports as cached for anything that has to appear instantly, and
  let the fancy one arrive after.
- **A video is not a cover.** 15 MB per game, and the library selection moves
  with the d-pad. Debounce it the way the host debounces `detailGame` (150 ms),
  or a fast scroll queues a download per step.

## 8. Module contract

The entry point default-exports a function taking `sdk` and returning
`{ splash, shell }` — both, always — and optionally `sounds` (§13). Neither
surface takes props beyond the ones listed here: everything else comes from the
SDK.

```js
export default (sdk) => {
  const { html, useEffect } = sdk.ui

  const Splash = ({ onDone }) => {
    useEffect(() => { const t = setTimeout(onDone, 1200); return () => clearTimeout(t) }, [onDone])
    return html`<div class="t-splash">GAMECORE</div>`
  }

  const Decor = () => html`<img src=${sdk.system.asset('santa.png')} class="t-santa" />`

  return { splash: Splash, shell: () => html`<${sdk.defaults.Shell} decor=${Decor} />` }
}
```

A theme may ship a stylesheet for its own markup and load it from its folder. The host waits for
that sheet (and its `@import`s) to load before it renders any surface, so a
splash is never painted unstyled; a sheet that fails to load does not block.

> **The host's own panels** (the dialogs, the session menu, `SettingsOverlay`) read
> these variables. Set them in your stylesheet:
>
> ```css
> :root {
>   --gc-overlay-scrim:  rgba(6, 18, 26, 0.55);   /* the full-screen backdrop */
>   --gc-overlay-blur:   blur(18px) saturate(115%);
>   --gc-overlay-panel:  rgba(12, 26, 33, 0.82);  /* the card itself */
>   --gc-overlay-border: rgba(255, 253, 247, 0.14);
>   --gc-overlay-radius: 22px;
> }
> ```
>
> The defaults are the dark UI's, including a near-opaque scrim — leave them
> alone on a light or photographic background and every panel goes black.
>
> `--gc-overlay-scrim` and `--gc-overlay-blur` also draw the layer behind the
> **session menu**, which is worth knowing if your theme exports `sessionMenu`:
> that markup is yours, but the surface under it is not, and a menu drawn with
> no panel of its own sits straight on the backdrop of the suspended game.
>
> The same applies to the accent. The host's settings widgets — focus rings,
> toggles, sliders, signal bars, the on-screen keyboard, the theme picker's
> marker — are drawn with inline styles and read three more variables:
>
> ```css
> :root {
>   --gc-accent:        #F0761E;   /* focus, fills */
>   --gc-accent-soft:   #FE9D7C;   /* secondary text */
>   --gc-accent-bright: #FFFDF7;   /* figures, emphasis */
> }
> ```
>
> Set them or your settings screen stays the default purple on your own
> background.

## 13. Sounds

A theme can **add** sounds and **replace** the five UI ones.

`move`, `confirm`, `back`, `launch` and `startup` are fired centrally by the
input bus, before any screen is involved. That used to mean there was no hook
for a theme to take them over: a shell that had redrawn every screen still
answered every press with the stock bip, because the bus sits *under* the theme
layer. The seam is now the same one `homeView` draws — **the bus keeps the
*when*, the theme gets the *what*.**

### Declaring them

In the manifest, for files you ship:

```json
{ "id": "arcade", "sounds": { "move": "assets/tick.wav",
                              "confirm": "assets/coin.wav" } }
```

Or from the module, which also accepts a function — the shipped themes
synthesize rather than ship audio, and replacing one bip should not mean
bouncing a wav:

```js
return {
  splash: Splash,
  shell: Shell,
  sounds: {
    move: (ctx, out) => {                    // `out` is already at the player's volume
      const o = ctx.createOscillator()
      o.type = 'square'; o.frequency.value = 1200
      o.connect(out); o.start(); o.stop(ctx.currentTime + 0.03)
    },
  },
}
```

The module wins over the manifest for the same name, exactly the way
`{ ...DefaultSettingsPages, ...ownPages }` works.

Every shipped theme but the default does this: `lib/sounds.js` in Jelly, Orbit,
Shelf and Summer returns all five, built from two small helpers in
`lib/synth.js` (an enveloped tone and a burst of filtered noise). Copy that
pair as a starting point; the default theme keeps the host's bips.

### The cascade

**Your sound → the host's sound → silence.**

Declare `move` alone and the other four stay the host's — replacing one sound
does not saddle you with synthesizing the rest. A name neither of you has is
silent rather than an error, which is what lets you add sounds of your own:
`sdk.system.playSound('coin')` plays your coin, and does nothing in a theme
that never declared one.

A file that 404s or will not decode is dropped back to the host's sound. One
typo'd path costs one bip, not the theme.

### The two rules, unchanged

- **The player's sound setting always wins.** This is enforced, not requested:
  nothing plays while sound is off, and the `out` node you are handed is
  already scaled to their volume, re-read on every play so moving the slider in
  Settings → Audio is heard immediately. Connect to `out`, **not** to
  `ctx.destination` — the second is how you would escape the slider, and a
  theme that can be louder than the player allows is a theme they can only
  silence by uninstalling it.
- **A game on screen means silence.** `playSound` (yours or the host's)
  plays nothing while a game or app holds the screen.
- **Stop when nobody is listening.** A loop *you* start is outside all of the
  above, so read `sdk.system.sound` (`enabled`, `volume`) and follow it. A game
  running or the box asleep means silence; `useIdle` in Summer shows the
  pattern.

`sdk.system.getAudioContext()` is still there for ambience rather than events —
`themes/summer/lib/ambience.js` is the worked example: surf from
filtered noise, no audio file, no loop seam.

**What you still cannot do is decide when a UI sound plays.** You supply
`move`; the bus decides that a d-pad press is a `move`. That is the same line
`homeView` draws, and it is why a themed frontend cannot get navigation
feedback subtly wrong.

## 13b. Haptics

Same shape as the sounds, and for the same reason: you supply the *what*, the
bus keeps the *when*.

```js
return {
  splash: Splash,
  shell: Shell,
  rumble: {
    'gp:confirm': { duration: 35, strong: 0.35 },
    'gp:back':    { duration: 22, weak: 0.4 },
    // A sequence plays back to back. `delay` is the gap before a step.
    'gp:menu':    [{ duration: 18, weak: 0.5 }, { duration: 18, weak: 0.5, delay: 40 }],
  },
}
```

`duration` and `delay` are milliseconds, `strong` (low-frequency motor) and
`weak` (high-frequency) are 0–1. Keyed on the `gp:*` event names, so ○ can feel
different from ✕ without the host having to invent a vocabulary of feelings
first.

**Nothing on this box vibrated before, and nothing vibrates now unless a theme
asks.** There is no default table. A player who wants none of it turns
*Controller vibration* off in Settings → Audio, and that setting is enforced
here the way the volume is enforced on sounds — you cannot play through it.

Bounded, like `launch.ms` and the grid: a burst is capped at 1 s, a pattern at
3 s and 8 steps, magnitudes clamp into 0–1. A pad that buzzes for a minute is
not a look, and unlike a broken grid you cannot see it on screen to work out
what is wrong — it just reads as a broken controller.

`sdk.input.rumble(pattern)` is there for the moments the bus cannot know about:
your launch ceremony landing, your splash's impact frame. It is refused while a
game is running — the emulator owns the pad then, motors included. Use the
table for anything that is a response to a button press, or you have moved a
behaviour into the presentation layer.

Most pads report no actuator at all through Chromium, so treat all of this as
something that may simply not happen. It is feedback; it is never the only way
the player is told something.
