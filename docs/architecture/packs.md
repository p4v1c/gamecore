# Packs

A pack is one folder that describes an emulator, a console or an application. It is **data only**: what a pack needs done is a name the program knows. Code: `backend/src/packs/`, `catalog/`, `platform/src/*/programs.rs`.

## A pack

| In `catalog/<id>/` | |
|---|---|
| `pack.json` | the fields; the structs of `backend/src/packs/pack/` are the format |
| `logo.png` or `logo.svg` | of the tile |
| `art/` | pictures a theme may use: `console.webp`, `pad.webp` |
| `bezel.png` | the frame around its games, copied once to the player's `assets/overlays/<overlay.asset>` |
| `seed/` | the emulator's first settings; what differs is in `seed/linux/`, `seed/windows/` |
| `tests/fixtures/<system>/<scenario>/` | the settings expected after pads came and went |

`"linux": {}` and `"windows": {}` are laid over the other fields before anything is read, so a `Pack` is always the one of the running system. Without a block for a system, the pack does not exist there. A file of the Python editions has no blocks: its fields are those of the running system, whatever PC it was written on, and an update makes no tile for an install the system does not know.

An unknown field, or a name no code answers to, refuses the pack **when it is loaded**, never at a launch.

## Which one wins

| Tier | Folder | May carry privileged fields |
|---|---|---|
| shipped | `<ROOT>/catalog` | yes |
| signed channel | `<DATA>/catalog-ota` | no |
| owner | `<DATA>/config/catalog.d` | no |

A later pack replaces the whole one before; only its pictures stay. A bad pack is left out with a line in the log, and the one before it counts. There is one list of privileged fields, `loader::PRIVILEGED`: they write outside the emulator's folder or act as root. Nothing switches it off.

Every folder a pack may write in is checked when it is read (`pack/places.rs`, `is_place`), those of `profileSaves` too, with their `..` taken as text. `seed::check_place` looks again at the moment of writing, with the links followed: on Windows that is also what sees through a junction or a short name. The names of folders the session runs files from are a list, and no such list is whole: read a pack before copying it.

## What it is used for

| Asked | File | Good to know |
|---|---|---|
| the grid after an update | `merge.rs`, pure: rows and packs in, rows and notes out | what the owner changed stays; only a launcher that points at nothing is repaired. A line of the former RetroArch script is written anew with the owner's own core, settings and options, also for a console that has no pack here: it starts, without what a pack adds (pads, saves, bezel) |
| the tile | `tile.rs` | one builder, for an install and an update |
| the first settings | `seed.rs` | the player's file is copied once to `.bak-preinstall`; ours is never |
| pads | `pads.rs`, `pads/retroarch.rs` | below |
| starting | `plan.rs` | made from the **tile**, which the owner may have changed; the pack adds what it knows |
| corrections without a release | `ota.rs` | off: no address, no key |

## Pads

A behaviour changes text into text. The engine reads the file, asks it, checks the place and the deadline, keeps `.bak-ctrlmodel` once, and writes. So a behaviour cannot write elsewhere, or after the game has started.

Whoever changes an emulator's settings file holds `packs::settings_alone` from the reading to the writing: two pads that come at once would else undo each other. Putting the settings back at the end of a game is `launch`'s.

`release` takes the player's lines away and leaves the rest: it does not go back to the seed. `renumber` runs just before a start on Windows only, where RetroArch's SDL lists the pads in an order of its own.

A new family is a file in `pads/`, a name in `PadBehaviour` that `rules.rs` no longer refuses, and its recorded scenarios. With the second one, `pads.rs` gets its `match`.

## RetroArch

`"launch": {"kind": "retroarch", "core": ..., "config": ...}`. The program is started by itself; the script of the Python editions is gone, and both the tiles and the copied packs that name it are understood. On Windows a folder with an accent is given by its short name, and the ROM keeps its own: saves are called after it.

**A pad that comes back during a game may take the place of another one.** The fault is RetroArch's (`sdl_joypad.c`, 1.22.2): SDL gives a place in its list when a pad comes and a number of its own when one leaves, and RetroArch takes both for the player's place. Closing the game and starting it again puts it right. Another `input_joypad_driver` was refused:

| Driver | Why not |
|---|---|
| `xinput` (Windows) | tried with two Xbox pads, good; but it hears XInput pads, and PlayStation pads are not |
| `udev` (Linux) | it gives a pad its place back, but numbers the buttons by the codes of each pad. The lines GameCore writes hold SDL's names, the same for every pad: each model would need numbers of its own, and a real pad to prove them |

## Write one

    gamecore check-packs [folder]

reads the packs as the server does, for both systems, then looks for what only a review would find: a pad's GUID or somebody's home folder in a seed, two owners for one emulator, a Linux path in a Windows pack.

## Different from the Python editions

| Then | Now |
|---|---|
| Linux: an owner's pack kept `files`, `secrets`, `udevRule`; a setting trusted its code | one list, no setting, no code |
| any absolute path in `config.dest`, `bios.dir`, `perGame.path` | an emulator's folder, or one of the pack's own in plain sight in the player's home; never a hidden one, nor one the session runs files from |
| the channel read the whole answer, then looked at its size | it stops at 2 MiB |
| Linux: "run `gamecore-emu install`" when no Flatpak is there | the sentence of Windows: there is a pad, no keyboard |
| Linux: a new application got its tile whether or not its program was there | one with an `install` waits for it, as an emulator does |
| `seedMustNotContain` and other patterns may look ahead | they may not: a pattern must not be able to hang a launch. The one of DuckStation's old pack is understood |
| `@EMULATORS@` on Windows only | on both: an AppImage of GitHub is there too |
| the channel took an unreadable `applied.json` for version 0 | it refuses the bundle: an older one is signed too |

## Not proven

- `platform/src/windows/programs.rs` is compiled, not run.
- `renumber` asks the SDL2 beside the emulator for its order and falls back on a guess. The real `SDL2.dll` of RetroArch was never asked.
- `catalog/ppsspp/logo.png` comes from the Python editions; where it was taken from is not recorded.
