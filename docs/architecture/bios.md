# BIOS, firmware and key files

`backend/src/bios/`. These files are the player's own dumps. GameCore says which are missing and files what the player drops; it never says where to find one (a test looks for links).

## What a console lacks: `check.rs`

A pack names its files in `bios`. Three verdicts:

| Verdict | Meaning |
|---|---|
| `absent` | not there |
| `mismatch` | there, with another content than the ones the pack lists |
| `ok` | there. `verified` says whether its content was compared |

A console is as good as its worst **required** file. A launch is refused only for a required file that is absent, and the sentence names the file and its place. A dump the pack does not list works all the same, so it refuses nothing. A check that cannot run refuses nothing either.

Hashes are kept by path, size and time: `GET /sysinfo` is asked all the time.

## The dropped folder

`<DATA>/bios`. The player copies files, folders or zips there. What was dropped is never changed: a console added later takes its files from it.

1. `watch.rs` compares the folder every 5 s with the last look: the names, sizes and times, the consoles on the grid, the version of GameCore. Two comparisons that agree mean that the copy is over. On Windows the lock of the program that copies is asked too. Nothing happens while a game is on.
2. `intake.rs` lists the files and opens the zips, within `Limits`. Links are not followed. `zip_file.rs` writes each member to a numbered file of `.work`, never to its own path. A member above 256 MB is left in its zip and counted as unknown: no BIOS file is that big, and each member is held in memory.
3. `identify.rs` says what each one is: by its hash, then by its content, then by its name **and** size.
4. `place.rs` copies each to the place where its emulator reads it, and gives one row per dropped file.

A file that is already there stays, unless the player chose the dropped one, or the dropped one is a known dump and the present one is not. The old one goes to `.replaced/<date>/<system>/` first. A DSi NAND is never replaced: it holds saves.

`config/bios-folder.json` keeps the rows and the hash of what was filed. That hash matters: melonDS writes into its firmware, which would otherwise look like another file.

## Firmwares of the PlayStation 3 and the Switch

They are recognised and grouped (one row per firmware, never two mixed), and handed to `InstallFirmware`. No pack of this version installs one, so the row says so. When a pack does, give its function to `Watcher::default`. What is around it is ready and tested: games of that console are refused meanwhile, a game that has started puts the install off, and an install cut by a power cut is done again.
