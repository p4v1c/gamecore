# Profiles

`backend/src/profiles/`: who plays, their hours, their saves, and the settings of one game.

| File | What |
|---|---|
| `profile.rs`, `people.rs` | the rules of a profile, then what the routes do with `config/profiles/profiles.json` |
| `playtime.rs`, `playtime_repair.rs` | hours by profile; at the start, those of a file the library no longer lists |
| `placement.rs` | the order of a placement, its ledger and its undo |
| `declared_saves.rs`, `pack_paths.rs` | what a pack or a port says of its saves, and where that is on this PC |
| `save_options.rs`, `save_folders.rs` | the two ways to move saves: an option of the emulator, or a link in place of a folder |
| `late_saves.rs` | a save that is not on the disk yet |
| `game_settings.rs`, `presets.rs`, `settings_panel.rs` | settings of one game: writing, versions, the panel |
| `settings_text.rs` | one option of an `ini` or `yaml` file, changed in place. The only editor of this feature |

## Placing saves

The first profile plays on the emulator's own places. Anybody else plays in `emu/profile-saves/<profile>/<pack>/`, and saves are never copied.

Order of a placement, each step on the disk before the next:

1. The ledger `emu/profile-saves/.placed.json` names every option and folder, and the game that needs them.
2. `.primary.json` keeps the owner's values of the options. Its keys are those of the present editions.
3. The emulator's file is written.
4. Each folder is renamed to `<name>.gamecore-primary`, and a link takes its place.

The end of a session gives everything back in the same order, and only then is the ledger entry removed. A step that fails leaves the entry: the next end of any game, or the next start of the server, tries again. `release_leftovers` runs after `launch::adopt` and before the port opens, so a game that still runs keeps its places.

- Two games may share the same places (gb, gbc and gba are one emulator). The ledger holds every run that needs them; the last one that ends gives them back.
- One mutex is held for the whole move, by the worker itself. A placement that passes its 15 seconds refuses the launch, and its undo waits for the late worker. A switch of profile takes the same mutex.
- Two real folders where one is expected are never merged: the error names both, and the launch is refused.
- `placement/tests.rs` cuts a real process at every `crash_point` of a placement and of its undo.

## Settings of one game

`config/per-game/<system>/<game id>.json` is the original, and says what each option was before. It is written before the emulator's file. Both go through the launch's `Deadline`, so nothing is written under a game that runs.

## What changed from the Python editions

| Before | Now |
|---|---|
| A power cut left the last profile's saves in place until that emulator started again | given back at the next start |
| A placement that passed its limit could still move folders after the refusal | its undo waits for it |
| The settings window of an emulator saved as the first profile, and counted as play | it has the saves of who plays, and no hours |
| The repair of the hours looked at the first profile only | every profile |
| `key=value` was written a second time as `key = value` | replaced where it is, spaces and line ends kept |
| A `profiles.json` with an id that is not letters and digits was read, and every launch of that profile refused | that file counts as broken: it is kept aside and the box starts with one profile. An id names a folder. Any other odd field counts as absent |
| A descriptor of a disc was read whatever it was | one that is not a file, or is over 1 MiB, is not read |
| melonDS refused a second profile when its folder of saves was set by hand | that folder is kept in `.primary.json` and given back |

Kept: a deleted profile leaves its saves and its hours on the disk, and the standby screen still counts those hours.
