# Interface

React 18, Vite, Zustand, no router. One interface for both systems: a sentence is chosen by `platform` (`GET /sysinfo`), a section by its capability, never by a test of the browser's system. One exception: a theme is built without waiting more than 300 ms for that answer, and then reads the system from the browser (`lib/box.ts`, `askPlatform`). `frontend/src/DESIGN.md` holds the look, [the theme documentation](../themes/README.md) what a theme may replace.

```
frontend/
  index.html cover.html overlay.html   the interface, the launch cover, the bezel
  src/App.tsx          the kernel: pad, socket, splash, who owns the screen, error boundaries
  src/store/           one store
  src/api/             one function per address, grouped by feature
  src/hooks/ src/lib/  the pad bus, the socket, the theme loader and what is tested alone
  src/components/      the screens; `components/defaults.tsx` is what a theme may reuse
  src/settings/        the settings screen, written in the theme SDK's idiom, colours left to each theme
  src/windows/         cover and bezel, without React
  pictures/            pictures of every screen, before and after a change
```

## Kernel, shell, views

| Layer | File | Holds |
|---|---|---|
| Kernel | `App.tsx` | what no theme can take: the pad bus, the socket, the three reserved buttons, the splash slot and its 20 s limit |
| Shell | `components/DefaultShell.tsx` | the stacking, the modals, which button opens which screen. A theme draws this one with parts replaced, or its own |
| Views | `HomeScreen/DefaultHomeView.tsx`, `LibraryScreen/DefaultLibraryView.tsx` | markup only: the props are in the `types.ts` beside them |

A screen keeps every decision (paging, focus, sort, search, launch); its view receives them. A theme that throws gives the interface back to the default shell; two throws and it is refused at start. A theme whose files could not be downloaded is not a throw: the page reloads, three times at most (`lib/themeSafety.ts`).

`modalDepth` counts the modals that are up: every screen ignores the pad while it is not 0.

## What is loaded, and when

The first script holds the kernel, the home and the library. Its limits: 300 KB, 10 KB for cover and bezel (`frontend/scriptBudget.ts` refuses a larger build), six requests for the home screen (`HomeScreen/homeRequests.test.tsx`).

| Loaded later | When |
|---|---|
| settings, pad screen and mapping wizard, CRT standby (`components/later.tsx`) | when opened; all of them once the interface has been idle after the start, so that opening them does not wait |
| `framer-motion` (`lib/framer.ts`) | the first time a theme reads `sdk.ui.motion` or `sdk.ui.AnimatePresence`. The read throws the promise of the file; the theme loader waits for it and calls the theme again |

The host moves its own panels with `components/ui/ComeAndGo.tsx`: CSS transitions and the browser's animations.

- `GET /systems` carries `gameCount`, `GET /games?systems=all` every game: no screen asks one request per console.
- The built-in library draws the rows on the screen and a few around them (`LibraryScreen/GameList.tsx`). Its row heights are fixed in the code: a change of the row's text size changes them too.

## The pad: `hooks/useGamepad.ts`

One loop reads the pad at each frame and sends `gp:*` events on `window`; `onGp(event, handler)` listens. `useGamepadState()` gives what is held, for drawings.

1. While a game or Discord is on the screen, nothing passes but `gp:guide`.
2. `gp:guide` needs two presses within a second.
3. The left stick sends the directions; a held direction repeats after 275 ms, then every 100 ms.
4. Behind a game or Discord, once its window is up, the loop reads ten times a second; the server's own reading is the main way for `gp:guide`. The loop follows the session, not `document.hidden`: the shell turns throttling off, so a hidden page still says it is visible.
5. The press that follows a sleep wakes the box and does nothing else.

## The socket: `hooks/useWebSocket.ts`

One socket on `/ws`, opened again every half second. After a reconnection the state is read again over HTTP: an event may have been missed.

| Event | Effect |
|---|---|
| `game:started` | the session holds the pad, the curtain is up |
| `game:presented` | the game's window is there: the shell may hide its own |
| `game:loading`, `game:ready` | the launch cover goes up, and down |
| `game:running` | the whole state, for a page that has just connected |
| `game:backgrounded`, `game:foregrounded` | the run moves between the screen and the session bar |
| `bezel:show`, `bezel:focus`, `bezel:stop` | passed to the shell, which draws the bezel; it also comes down when the session leaves the screen |
| `game:finished`, `game:failed`, `game:notice` | the run ends; the reason is shown |
| `discord:state` | pad and sounds stop while Discord is on the screen |
| `standby:screensaver`, `standby:sleep`, `standby:exit` | the standby and its crossfade (`lib/standbyFade.ts`) |
| `power:sleeping`, `power:resumed` | black over everything, then the splash again. Wakes are counted, so one announced twice plays once (`lib/wake.ts`) |
| `gp:connected`, `gp:disconnected`, `gp:battery`, `gp:controllers`, `gp:guide` | toasts, pad screen, and the double press seen by the server |
| `theme:changed`, `profiles:changed`, `playtime:rekeyed` | read again |
| `catalog:*`, `update:*`, `bios:filed`, `rom_uploaded`, `storage:lost`, `wifi:portal` | their page, a toast or a question |

## Cover and bezel

Two pages of their own because the shell shows each in its own window, over or under a game. `cover.html` stays invisible until its pictures are decoded, then fades in once; the shell keeps the page and sends it the next game. `overlay.html` draws the bezel of the game that runs.

## Tests

`npm run test:run` in `frontend/`. A rule that was a bug once is named above its test: `// spec 10 R25`.

`pictures/take.mjs` takes every screen of the built-in interface and of the four themes in a browser without a window, with made-up data; `--compare <before> <after>` names the pictures that differ. Its first lines say how to run it.
