# Packs

A pack is one folder that describes an emulator, a console or an application. Most are data only. One that needs code brings it in the same folder, in Rust, compiled into the server. Code: `backend/src/packs/`, `catalog/`, `platform/src/*/programs.rs`.

## A pack

| In `catalog/<id>/` | |
|---|---|
| `pack.json` | the fields; the structs of `backend/src/packs/pack/` are the format |
| `logo.png` or `logo.svg` | of the tile |
| `art/` | pictures a theme may use: `console.webp`, `pad.webp` |
| `bezel.png` | the frame around its games, copied once to the player's `assets/overlays/<overlay.asset>` |
| `seed/` | the emulator's first settings; what differs is in `seed/linux/`, `seed/windows/` |
| `tests/fixtures/<system>/<scenario>/` | the settings expected after pads came and went |
| `pads.rs` | how the pads are written in the emulator's settings |
| `hooks.rs` | what else the pack does: around a launch, in the background, after its install |

`"linux": {}` and `"windows": {}` are laid over the other fields before anything is read, so a `Pack` is always the one of the running system. Without a block for a system, the pack does not exist there. A file of the Python editions has no blocks: its fields are those of the running system, whatever PC it was written on, and an update makes no tile for an install the system does not know.

An unknown field, or a name no code answers to, refuses the pack **when it is loaded**, never at a launch.

## What is there

44 packs, the same as both Python editions. 41 are offered on each system; `dolphin`, `mgba` and `ryujinx` are the former tiles of several consoles, and stay for who has them until `gamecore split-systems` moves their games.

| Kind | Packs |
|---|---|
| RetroArch, without code | `nes`, `fds`, `mastersystem`, `gamegear`, `sg1000`, `megadrive`, `megacd`, `sega32x`, `saturn`, `dreamcast`, `naomi`, `naomigd`, `atomiswave`, `pcengine`, `pcenginecd`, `supergrafx`, `mame` |
| a program of its own that finds the pads | `ppsspp`, `xenia` |
| a program of its own, pads by `pads.rs` | `azahar`, `cemu`, `duckstation`, `gamecube`, `gba`, `gopher64`, `melonds`, `pcsx2`, `rpcs3`, `snes9x`, `switch` |
| on the emulator of another | `wii` and `dolphin` (`gamecube`), `gb`, `gbc` and `mgba` (`gba`), `ryujinx` (`switch`) |
| native ports only, without an emulator | `shadps4`, `switch2` |
| applications | `steam`, `stremio`, `browser`, `youtube`, `twitch`, and `lutris` for the games of the PC |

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
| pads | `pads.rs`, `pads/` | below |
| the code of the packs | `code.rs`, `hooks.rs`, `backend/build.rs` | below |
| starting | `plan.rs` | made from the **tile**, which the owner may have changed; the pack adds what it knows |
| corrections without a release | `ota.rs` | off: no address, no key |

## Add an emulator

### Without code

1. A folder `catalog/<id>/` with `pack.json`, a logo, and `seed/` for the first settings. The nearest pack is the best start: `ppsspp` for a program of its own, `nes` for a console of RetroArch.
2. `"controllers"`: `"strategy": "none"` when the emulator finds the pads by itself, `"retroarch"` for RetroArch.
3. `gamecore check-packs catalog`, then `npm run check`.

Nothing in `backend/` names a pack, so nothing there changes.

### With code

Two files, each only when the pack needs it. `backend/build.rs` finds them by their name and makes the list; a new folder is enough.

| File | Holds | Asked for in `pack.json` by |
|---|---|---|
| `pads.rs` | `pub struct Pads;` with `impl PadCode for Pads` (`backend/src/packs/pads.rs`) | `"controllers": {"strategy": "own"}` |
| `hooks.rs` | `pub struct Hooks;` with `impl PackHooks for Hooks` (`backend/src/packs/hooks.rs`) | `"hooks": true` |

Either may have more files beside it: `mod layout;` in `hooks.rs` is `catalog/<id>/layout.rs`, and `super::pads` is the other one. It is code of the server like any other: same lints, same rules of the tree, no code for one system (ask `settings.system()`; what only a system can do goes in `platform/`). `cargo fmt` does not see it: `node scripts/format-packs.mjs` does. It is not in the release: the program holds it.

A pack that shares an emulator (`sharesEmulator`) has the code of the one it shares.

```rust
//! The pads of Example: one line a player, `Pad1 = <GUID>`.

use crate::{
    foundation::errors::Result,
    packs::{
        ini,
        pads::{Answer, Pad, PadCode, Settings},
    },
};

pub struct Pads;

impl PadCode for Pads {
    fn set_up(&self, settings: &mut Settings<'_>, pad: &Pad<'_>) -> Result<Answer> {
        let Some(inputs) = pad.inputs()? else {
            return Ok(Answer::Skipped(format!("nobody knows the buttons of {}", pad.pad.label)));
        };
        let key = format!("Pad{}", pad.player);
        settings.change(&settings.target()?, |text| {
            Ok(ini::set_keys(text, "Input", &[(key.as_str(), inputs.guid.as_str())])
                .unwrap_or_else(|| text.to_owned()))
        })?;
        Ok(Answer::Done)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_recorded_scenarios() {
        crate::packs::pads::scenarios::replay("example");
    }
}
```

`replay` plays every scenario that has a folder in `tests/fixtures/<system>/` and compares every file there, by its path under `config.dest`. A scenario that starts from a damaged file has it in `tests/before/<system>/<scenario>/`. Keep the scenarios that differ from one another.

What `hooks.rs` may say, each doing nothing until it is written:

| Function | When | Limit |
|---|---|---|
| `refusal` | before a launch: why it cannot start | 10 s |
| `prepare` | before a game: the files it must find. Writes through the `Deadline`; gives a remark | 3 s |
| `command` | the last change of the command, by the pads that are there. Also while the automatic setup of the pads is off | 3 s |
| `session` | with `"launch": {"session": true}`: `gamecore session <id> <program> ...` runs in the place of the program, in a process of its own, and ends when it does | none |
| `sync_library` | before the games of its tile are listed | none: cheap when nothing changed |
| `install_firmware` | the player dropped one in `bios/` | |
| `background` | as long as the server runs | |
| `after_install`, `before_remove` | with the program | |

**A session** stands in the place of a program that cannot be followed: one that hands over to another process, or that already runs. What it asks of the system is in `platform/src/interface/session_tools.rs`. It has no server and no `App`: only its arguments and the PC.

| Pack | Why it has one |
|---|---|
| `steam`, Windows | a Steam that already runs is brought into the game GameCore follows, in Big Picture; when it cannot be, it is closed and started again |
| `lutris`, Linux | Lutris stays after its game, or hands over to one that already runs: the game is followed by its `lutris-wrapper`. The pads are copied as Xbox ones through `uinput` for as long as it runs, and the real ones hidden. `GAMECORE_XBOX_PAD=0` in the environment of a game, in Lutris, turns that off |
| `lutris`, Windows | the shop that starts the game leaves before it: the game is followed by the folder it is in |
| `melonds` | one melonDS for each player, its two screens and its stylus ([README](../../catalog/melonds/README.md)) |
| `stremio` | its window opens on a relay at `127.0.0.1:8098`, which adds a keyboard for the pad to the official web interface. **Never change that port**: the account is stored under it |

`browser`, `youtube` and `twitch` have no code: they start the shell ([shell.md](shell.md)). Twitch signs in with a code typed on a phone, on its own television page: no key of ours is involved.

A program that only its maker's installer puts there (Steam, Stremio on Windows) is installed by `after_install`, through `platform/src/interface/installers.rs`. Its pack has no `install` block on that system, and the tile says "not installed" when the program is not there: Steam, whose tile starts `gamecore` itself, from `refusal`.

### A pack that replaces a shipped one

A pack of the owner's folder or of the signed channel is data, whatever files are in it: only `catalog/` is compiled. When it has the id of a shipped pack and asks for the code (`"strategy": "own"`, `"hooks": true`), it gets the code of that id. That is safe: the code is ours; it writes the pads in `config.dest` alone, which `is_place` has bounded for every pack and `check_place` looks at again; and the privileged fields are gone before the code sees the pack. One that asks for code this version does not have is refused as it is loaded, and the shipped one stays.

### Why no description of the pads in `pack.json`

Of the eleven emulators that have pads to write and are not RetroArch, only PCSX2 and DuckStation are written alike: a section for each player, copied from the first with another number. Even those want the numbers of the emulator's own SDL before a start on Windows, and a multitap that depends on who is there. The others keep a GUID, a name, raw numbers, JSON, XML or YAML. A description for one family would be a second language to learn beside Rust, so there is none: the two share code in `backend/src/packs/pads/`.

## Pads

`PadCode` changes texts and nothing else. The engine (`pads.rs`) reads, asks, checks the place and the time, keeps `.bak-ctrlmodel` once, and writes. So the code of a pack cannot write elsewhere, or after the game has started.

- `Settings` has the files under `config.dest`, by their name. One that is not there is `None`, and `write` makes it. All that changed are written together at the end, or none.
- `Pad` answers what an emulator may want of a pad: `inputs()` for GUID and raw numbers by **its own** SDL2, `seen_by(version)` and `list(version)` for the rest, `pad.sdl_name` and `pad.twin` for those that go by name. Never the answer of another library: they number the same pad otherwise. Two exceptions, for emulators with no library to ask: `seen_by_gamecore()` for one with SDL inside its program (Cemu on Windows), and `plain_inputs()` for one that uses no SDL (Snes9x on Windows). An error is passed on with `?`: "could not be asked" is not "unknown", and the pad is tried again.
- `Launch`, for `renumber`, gives the same for every pad at once: `list(version)`, `inputs(pad)`, `plain_inputs(pad)`, and `kept(pad)`, the mapping the owner once made by hand.
- The code runs twice for one pad, first without the lock, then with it on the texts of that moment. SDL is asked in the first and its answers are kept, so a slow one makes no other pad wait.
- `restore` gets the mapping the owner once made by hand (`config/controller-snapshots/<id>/`, also under the names of the packs this one replaced). It wins over `set_up`, unless the code answers `None`: of no use.
- `release` takes the player's lines away and leaves the rest: it does not go back to the seed. With it, `can_release` says `true`.
- `renumber` runs just before a start, by the numbers of the emulator's own SDL, or by those of Windows (`Launch::joysticks`). `SdlPad.number` is the player number SDL3 gives; SDL2 goes by the order of the list.
- Settings that are no pad's, such as the BIOS of PCSX2, are changed with `pads::edit` in `prepare`: the same care.

Whoever changes an emulator's settings file holds `packs::settings_alone` from the reading to the writing: two pads that come at once would else undo each other. Putting the settings back at the end of a game is `launch`'s.

`packs/ini.rs` edits sections and keys and leaves every other byte; one option of any file, YAML too, is `profiles/settings_text.rs`.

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
| `seedMustNotContain` and other patterns may look ahead | they may not: a pattern must not be able to hang a launch. `{"pattern": ..., "unlessFollowedBy": [...]}` says what is right after it. The one of DuckStation's old pack is understood |
| Linux: Cemu's pad was written only from a mapping made by hand | its GUID is written in GameCore's own table. A table made by hand stays as it is, and the first one the Linux edition gave, which was wrong (A was the left of the cross), is replaced |
| Linux: RMG had no first settings, so no pad until it had run once | it has some, as on Windows |
| `@EMULATORS@` on Windows only | on both: an AppImage of GitHub is there too |
| the channel took an unreadable `applied.json` for version 0 | it refuses the bundle: an older one is signed too |

## Not proven

- `platform/src/windows/programs.rs` is compiled, not run.
- `renumber` asks the SDL2 beside the emulator for its order and falls back on a guess. The real `SDL2.dll` of RetroArch was never asked.
- Cemu on Linux: the GUID is the one of the SDL2 of its Flatpak runtime (2.6). A later Cemu has SDL3, and would need its own answer. A DualShock 4 there was once seen with the GUID of the kernel's driver, where SDL's own driver gives another: with such a one the pad must be mapped once in Cemu, and that is kept.
- Snes9x on Windows: DirectInput is asked for the numbers by code that is compiled, not run. `every_joystick_has_a_number_and_a_path` asks the real one, on a Windows PC.
- RMG on Linux: the serial SDL3 gives is written as it is. Compared with RMG's sources, not with a pad.
