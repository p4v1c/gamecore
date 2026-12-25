# Bezels

A picture with a transparent hole, around a game that does not fill the screen. Linux only: on Windows `Machine::bezel_window` is `None`, nothing is followed and every route answers 404 `Not Found`.

## Which file does what

| File in `backend/src/bezels/` | Holds |
|---|---|
| `cascade.rs` | which picture a game gets, and what its options page may offer |
| `hole.rs` | the transparent part of a PNG, and its place in the game's window |
| `placed.rs` | the answer of `resolve`: picture, hole, correction. Reads the player's `overlays.json` |
| `drawn.rs` | where the emulator really draws, learned from two pictures of its window |
| `intake.rs` | an uploaded picture, and the pack an addon has downloaded |
| `follow.rs` | a bezel for as long as its game has the screen |

`platform/src/linux/bezel_window.rs` follows the window: the rules, over a small `Desk`. `bezel_window/desk.rs` asks X11. The picture is drawn by the shell's window over the game, `/overlay`.

## Which bezel

The first that answers. `source` of the answer names it.

| `source` | When |
|---|---|
| `off` | the player wants none for this game: not even the declared bars |
| `chosen` | the player named a file, and it is still there |
| `game` | `overlays/<system>/<any name of the same game>.png`, the first by name |
| `console` | `overlays/<system>.<console>.png`, the console told by an extension that no other one has |
| `system` | `overlays/<system>.png` |
| `declared` | no picture, but `overlays.json` has a `hole` |
| `none` | nothing |

Two names are one game when their identity is the same: no region, no accent, no leading article. A name that leaves nothing (`(USA).nes`, `A.nes`) has no bezel of its own and takes no choice: all such games would share it.

## Where the hole is

- Measured on the picture: the smallest rectangle around the pixels that are more than half transparent. The numbers in `overlays.json` are never updated on an installed PC and were wrong once; they serve when the picture has no readable hole.
- Scaled to `window_rect`, 1920x1080 when nothing is said. This is the `space` sent with the event: the page draws in fractions of it, so a 4K TV needs nothing more.
- A picture larger than 4096 on a side, or that takes more than 96 MB decoded, is not read.
- Corrected by what was learned, when no picture is drawn. With one nothing is measured: it covers all but its hole.

A correction is kept only when two pictures of the window, 1 s and 3.5 s after it was found, agree within 4 pixels, cover 25 % to 99.5 % of it, and are centred within 8. A wrong one would stay for ever; the logo of a loading screen passes none of these. Its key is `system[/console or -]@w:h`: these are on the players' disks.

## Following a game

`attach` starts when a session does, and for the sessions found alive by a server that starts again.

1. Every 200 ms: is the session in front, behind or gone?
2. Each time it comes in front the bezel is resolved again: the options may have changed while it was suspended.
3. The watch runs on a thread of its own, for as long as the window is there.
4. Its window is found: `bezel:show`. The session leaves the front, or its window goes: `bezel:stop`.

| End of the watch | Then |
|---|---|
| the window is gone, even before its bezel came | looked for again: it may have been a start screen |
| several windows, or none in time | nothing until the game leaves the front and comes back |

When the pictures cannot be read in 4 s (a hard disk that wakes up), the game starts without a bezel and it is tried again every second. The Python edition drew the declared bars instead, and kept them.

A correction that is written while the player leaves the game is kept, and shown at the return.

Never a bezel for an application, nor for the settings window of an emulator, which is a session of its system.

## The window

- **Full screen, not moved.** Placed on the whole screen as an ordinary window, KWin keeps it off its panel: 1280x756 on 800 lines, and the panel shows through the hole. A `window_rect` that does not start at 0,0 is a place of the player's own, and the window is then put there without decorations.
- **Several windows: hands off**, before the first move and once a second after, once they have lasted a second: RetroArch opens a second one for half a second at its start. A Wii U game with its second screen is a layout made by the pack.
- **Dialogs do not count, nor the windows of a suspended game.** Two consoles may be played by one emulator.
- **On a desktop** (`GAMECORE_CONSOLE_MODE=0`) the bezel leaves with the focus, after 300 ms. A console does not look: while a Wayland window is active, KWin names a helper without a class.
- **Read under the bezel.** The window is redirected by the Composite extension while samples are taken, or the picture would show the bezel.

## Events

| Event | `data` |
|---|---|
| `bezel:show` | `system_id`, `asset` (encoded address or null), `rect` (the hole, or null), `source`, `space` |
| `bezel:focus` | `active`; only on a desktop |
| `bezel:stop` | `{}` |

`shown` gives the present `bezel:show` to a page that connects during a game.

## What is not the same as before

| Before | Now |
|---|---|
| a window of 1920x1080 in the corner of a 4K TV | full screen |
| the ids in `GET`, `POST` and `DELETE /overlays/{system_id}` were not checked | 400 `Invalid system id` everywhere |
| JPEG and WebP accepted by type, then refused for having no hole | refused at once |
| a choice for a game without identity answered `ok` and was not kept | 400 |
| the settings window of an emulator got the bezel of its system | none |
| the windows of a suspended game counted, and took the bezel from the one in front | they do not |
| a system without a row in `overlays.json` had no bezel | its pack's `overlay.wmClass` serves |
| one odd value in `bezel-choices.json` or `bezel-corrections.json` | ignored; the others count |
| a start screen of less than half a second made the bezel flash | it gets none |
| `bezel-holes.json` | not written; an old one is left where it is |

## Not proven

On a real TV, 4K, HDR, and with real emulators. A game that draws in a native Wayland window has no bezel: X11 does not show it.

The display is found by `desktop_access::connect()`, as for the windows of games: the server is a system service without `DISPLAY`.

To run the window code on a real display, see the top of `platform/src/linux/bezel_window/tests.rs`. Done on 2026-12-24 in a virtual machine, on openbox with picom and on Plasma under Wayland. On openbox also without `DISPLAY`, as the service runs.
