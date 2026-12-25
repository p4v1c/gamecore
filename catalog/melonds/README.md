# Nintendo DS (melonDS)

What this pack does that its `pack.json` does not say. All of it runs in `gamecore session melonds`, beside the emulator.

| With a pad | One player | Several |
|---|---|---|
| L3 | both screens, or the top one alone in 16:9 | nothing |
| right stick | moves the arrow on the touch screen | on the player's own |
| R2, or the right stick pressed | touches | touches |

The arrow comes when the stick moves and leaves 5 s after its last use.

## Two to four players

Two pads or more, and each player gets a console: one melonDS with an instance per player, linked by melonDS itself (local multiplayer inside one process). Each has a column of the TV, the top screen above the touch screen.

- Player N is the Nth pad by its number, so a hole between two numbers opens no empty console.
- `instances.rs` writes each instance in `melonDS.toml` just before the start: pad, F11, two windows. What the first instance had for one player is parked in `melonDS.solo.json` and given back at the next game of one player.
- melonDS has no command line for a second instance: its own menus are pressed, `Launch new instance`, then `Open recent` with the game as the only recent one.
- With the DS files (Settings, BIOS) every player lands on the DS menu, where multiplayer and DS Download Play start. The 128 KB firmware of a DSi or a 3DS has no menu.
- A new player gets an empty save, `<game>.sav.2` to `.sav.4`: melonDS would copy player 1's. One that exists is never touched. Not for a `.zip`, whose save is named after the file inside.
- A second mouse, once used, gives each player a stylus as well. One mouse stays the pointer of the PC.
- With the automatic setup of the pads off, only the instances the owner wrote himself are opened.

## What is surprising

- An instance without its `[InstanceN]` section makes melonDS crash and empty its settings: the section is always written, and an instance without one is never opened.
- L3 on Linux presses `View > Screen sizing` and `View > Aspect ratio`; on Windows a menu would show, so a second window with the top screen is shown and hidden instead.
- melonDS for Windows reads its command line in the wrong alphabet: a game with an accent in its path is opened through `Open recent`.
- On Linux, melonDS is started with `QT_LINUX_ACCESSIBILITY_ALWAYS_ON=1`, or Qt tells nobody about its menus. The touch screens need `/dev/uinput` (`hostAccess.uinput`).
