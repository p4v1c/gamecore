# Theme SDK — specification

A theme **replaces part or all of the UI**. It is not a skin: there is no CSS
layer to override in this app (see below), so a theme ships components, not
styles.

## Read this first

| You need | Read |
|---|---|
| The pad bus, the socket, the store, the `api` object | [`../architecture/frontend.md`](../architecture/frontend.md) |
| What a theme can replace, screen by screen | [surfaces.md](surfaces.md) |
| The object a theme receives, and what it can do with it | [sdk.md](sdk.md) |
| Prompts to write a theme with an AI | [PROMPTS.md](PROMPTS.md) |

In this repository the themes are in `themes/<id>/`. On the player's disk they are in
`config/themes/<id>/` of the data folder: the paths below that start with `config/`
are those.

## 1. Why themes ship components, not stylesheets

Most React components style themselves with inline style objects, colours
included. The exceptions carry their own sheet: the shared settings screen
(`frontend/src/settings/`, written in the SDK idiom) and a few full-screen parts
such as the standby.

An external stylesheet cannot override an inline style. So a theme cannot
restyle the existing UI — it replaces the components that contain the styling.
Inside its own markup a theme is free to use classes and a stylesheet of its
own.

## 2. Buildless

A theme is a directory of plain files. No bundler, no `node_modules`, no
compile step — the dropped folder is exactly what runs, the same principle the
addons repo already follows.

The entry point is a native ES module. Themes author markup with a tagged
template instead of JSX, which needs no transform. The host supplies React, the
hooks and Framer Motion through the SDK object, so a theme never imports them
and there is never a second React in memory. Framer Motion is a file of its own,
fetched the first time a theme reads `sdk.ui.motion` or `sdk.ui.AnimatePresence`:
prefer CSS, and a theme that needs neither costs the box nothing. If you read them
in the factory, do it on its first line: that first read stops the factory, which
runs again from the top once the file is there. Whatever it had subscribed before
(`onWsEvent`, `onGp`, a listener on `window`) would then be subscribed twice.

## 3. On disk

| Path | Contents |
|---|---|
| `config/themes/<id>/theme.json` | manifest |
| `config/themes/<id>/index.js` | ES module, entry point |
| `config/themes/<id>/views/`, `lib/` | one feature per file (§5) |
| `config/themes/<id>/theme.css` | the theme's own stylesheet |
| `config/themes/<id>/css/*.css` | the stylesheet split by concern; `theme.css` only `@import`s them in cascade order (served no-cache, so imports never go stale). `frontend/src/themes/shippedThemes.test.ts` reads the whole sheet |
| `config/themes/<id>/preview.png` | thumbnail for the settings page |
| `config/themes/<id>/assets/` | images, fonts, audio |
| `config/theme.json` | the active theme, written by the API. Per-device: not in git, not in the OTA archive |

They live under `config/` of the data folder, which an update never touches: that
is what protects `systems.json`, your mappings and the playtime. The bundled
themes are the one exception, decided by `version`:

| On the box | In the release | What happens |
|---|---|---|
| — | yes | installed |
| yes | — | **never touched.** A theme you wrote is yours; the update only ever looks at what shipped |
| yes | newer `version` | replaced; the previous copy is kept in `config/themes/.prev/<id>/` |
| yes | same or older `version` | left alone |

The unit is the directory, so there is no merge and no half-updated theme built
from two releases. The swap is staged and renamed into place, so a theme is
never observed half-written and never briefly missing.

This is why `version` is mandatory. It is your statement that something
changed, and it is the only thing that decides whether a box takes your fix —
so **bump it in `theme.json` whenever you publish a change**, or the release
will ship a theme no box installs.

The cost is the honest one: editing a bundled theme in place on a box, without
bumping its version, means a later release can replace that edit. It is kept
under `.prev/<id>/` rather than lost, and the list of themes skips any directory
starting with `.` or `_`, so nothing there is ever offered to a player. Only
the most recent replacement is kept.

Your selection (`config/theme.json`) is untouched throughout — it is not in the
archive.

## 4. Manifest — `theme.json`

| Field | Type | Required | Meaning |
|---|---|---|---|
| `id` | string | yes | must equal the directory name |
| `name` | string | yes | shown in Settings → Themes |
| `version` | string | yes | the theme's own version |
| `api` | integer | yes | the lowest SDK version the theme needs (§10); the host's is `SDK_VERSION` in `frontend/src/lib/themeSdk.ts` |
| `author` | string | no | |
| `description` | string | no | one line, shown under the name |
| `entry` | string | no | defaults to `index.js` |
| `preview` | string | no | defaults to `preview.png` |
| `styles` | string | no | defaults to `theme.css`; injected automatically when present |
| `provides` | string[] | yes | must list **every** surface: `["splash", "shell"]` (§5) |
| `home` | object | no | `{ "cols": 8, "rows": 1 }`: another dashboard grid (§5b) |
| `boot` | object | no | `{ "background": "#F4F2ED" }`: the colour your splash starts on (§5) |
| `launch` | object | no | `{ "ms": 1520 }` — how long your launch animation needs before the game starts (§5c) |
| `sounds` | object | no | `{ "move": "assets/move.wav" }` — UI sounds you replace (§13) |
| `settings` | object | no | `{ "pages": [...] }` — which host settings pages your own menu opens (§5d) |

A folder whose name starts with `_` is a **template, not a theme**:
`config/themes/_skeleton` is there to be copied, and never appears in
Settings → Themes. Name your own theme without the underscore.

`provides` is both declaration and gate: a surface must be listed here *and*
exported by the module. Miss either and the theme does not load at all — it is
not selectable, and if it was already active the default frontend runs whole.

## 9. Fallback and composition

| Situation | Result |
|---|---|
| A surface missing from `provides`, or from the module | the theme does not load; the default frontend runs whole, reason shown in Settings → Themes |
| The shell throws while rendering | the default frontend, and the crash is recorded |
| A themed splash throws, or never calls `onDone` | the default splash, or the host moves on after 20s |
| Module fails to load | theme rejected, default frontend, reason surfaced |

Note what is *not* in this table: a per-screen fallback. Completeness is checked
once, at load. Either the theme runs or the default does.

## 10. Compatibility

- `api` major greater than the host's → theme is listed but **not selectable**,
  with the reason shown.
- `api` major lower → loaded while the host still supports that version.
- Adding a surface or an SDK key does **not** bump the major. Removing one does
  — and so does a shipped theme coming to *require* one, which is what SDK 2
  and SDK 5 both are. See `frontend/src/lib/themeSdk.ts` for the incident that
  established the rule.
- Theme files are never cached. The entry module's URL is timestamped, and
  `/themes` is served with `Cache-Control: no-store` — the entry's own relative
  imports and its stylesheet resolve without that query, so a header is the only
  thing that covers them. Electron's HTTP cache has hidden UI changes before.

## 11. Safety

The project had no error boundary at all before this: a React throw produced a
white screen. With themes running arbitrary JS on a TV with no pointer, that was
the failure mode to close first. What is in place:

1. **A boundary around the shell** — the theme renders one tree, so one throw
   inside it hands the whole frontend back to the default. There is no
   half-running theme to reason about, which is the point: the first design had
   a boundary per surface and left you with a UI that was partly one theme and
   partly another. The splash has its own boundary, for the same reason.
2. **A global boundary** — anything that escapes lands on a readable message
   naming the rescue combo, never a white screen.
3. **Crash counting with an amnesty** — two crashes and the theme is refused at
   load. The counter is cleared only after the theme has stayed up 20 s without
   a surface crashing; clearing it merely because the *module* loaded meant a
   theme that broke on every boot never reached the limit.
4. **Persisted safe mode** — the reason is shown in Settings → Themes, and
   picking the theme again is what retries it.
5. **A rescue input** — hold **L1 + R1 for 2 s** anywhere to force the default
   theme, even if nothing renders.

Enforced by the core, not by convention:

- a theme cannot bind `gp:guide`, `gp:menu` or `gp:power` (§6a);
- it cannot write `modalDepth` or `powerPending`;
- the `decor` layer is `pointer-events: none`;
- a theme cannot remove the focus indicator.

A theme has access to `sdk.api`, so it can launch games and power off the box.
On your own machine that is "don't install junk". If themes are ever shared
between users, it becomes a real threat model.

## 12. Performance

The box also runs emulators, on a TV, at 1080p.

- Decor stops while a game is running — the UI already suppresses everything
  during a session.
- Decor stops during standby and the screensaver.
- Animate `transform` and `opacity` only.
- Cap the number of simultaneously animated elements.

## 14. Editing a theme

Theme files are served with `Cache-Control: no-store`, so **save and reload** is
the whole loop — no version bump, no cache clearing. (The loader also
timestamps the entry module and the stylesheet, but only the backend header
covers the entry's own relative imports.)

If a reload seems to change nothing, the theme almost certainly failed to load
rather than loading unchanged: open Settings → Themes, where an unusable theme
is listed as not selectable with the reason next to it.

## 15. Authoring loop

1. Copy the skeleton theme.
2. Edit `theme.json`, write one or more surfaces.
3. Copy the folder into `config/themes/` of the data folder.
4. Settings → Themes → select.
5. Iterate: reload, there is nothing to compile.

## 15b. Installing one from somewhere else

Copy the theme's folder into `config/themes/` of the data folder, under the name its
`theme.json` gives as `id`, then select it in Settings → Themes. Nothing runs and
nothing is compiled: a theme is plain files (§2). One the box cannot load is listed
there with the reason, and is never selectable.

> A theme is arbitrary code with access to `sdk.api`, so it can launch games
> and power the box off. Installing somebody else's is a trust decision: read what
> you install.
