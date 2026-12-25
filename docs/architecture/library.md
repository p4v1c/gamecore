# The library

The grid, the games of a console, pictures and logos, external disks, what a game says about itself, and two commands typed by a person. Code: `backend/src/library/`, `platform/src/*/disks.rs`.

| Part | File | What it decides |
|---|---|---|
| grid | `grid.rs` | the rows of `GET /systems`, how many games each has, one list of every game |
| games | `games/scan.rs`, `discs.rs` | which files of a folder are games, which a disc hides |
| lists in memory | `games/kept.rs` | whether the last list still says what the disk says |
| pictures | `pictures.rs` | which file is the photo or the logo of a tile |
| ids | `ids/` | serial, title and identity of a game, from its own file or its name |
| disks | `disks/` | links, arrivals, departures |
| commands | `split/`, `import/` | `gamecore split-systems`, `gamecore import-data` |

## Lists

`GET /systems/{id}/games` reads the folder once, then answers from memory while all of this holds:

| Checked | Why |
|---|---|
| date of the folder, of each `.cue` `.gdi` `.m3u` that was read | a game added or taken away, an edited list of discs |
| the answer of `ports` for each script | a permission changes no date of the folder |
| the text of the tile's and the pack's rules | an edited extension |
| age: 60 s, 10 s when the folder is on another disk | exFAT and network disks miss dates; the size of a game being copied changes none |

A folder that changed less than two seconds ago is read again: FAT keeps its dates to two seconds. When the names differ from the last list, `media::fetch_ahead` is told. A folder that is not there is an empty list: an unplugged disk is no error. Neither that nor a folder that could not be read is kept, or told to `media`.

`gameCount` is in `GET /systems` only. The counts run apart and are waited for two seconds: a disk that sleeps costs the number, never the grid. The counts are those of the lists above, never the ones of the last scan as they were: a game sent from a phone would be missing from the home. Lists of games run in the family of workers `games`, the grid and its pictures in `library`: three folders that hang leave the grid and its logos. The lists of the other consoles then answer 503 too. `GET /games?systems=all` gives the games of every console with their `system_id`, so that a search asks one question.

Budgets, warm: `GET /systems` 5 ms, every game of 2000 in 20 ms. `games/list.rs` tests with three times the margin the second, and of the first only the counting of the lists: its pictures and the route itself are not timed.

## The games of the PC

The folder of the pack `lutris` holds a file for each installed game, made by its `sync_library` before each listing. A failure is logged, and the folder is listed as it is.

| | Linux | Windows |
|---|---|---|
| From | the library of Lutris, read only | the installed games of Steam, Epic and GOG |
| File | `Celeste.lutris`: its number in Lutris | `Celeste.url`, with the mark of GameCore; it also works from Explorer, but for GOG |

- The hours, the covers and the settings of a game are filed under the name of its file. So a file keeps its name when the shop renames the game, and a game installed again finds its old one.
- Only files of ours are changed or deleted. One of the player's with the wanted name stays, and the game gets its shop behind its name.
- A shop that cannot be read changes nothing: every file stays. So does that of a game whose drive is not plugged in.
- A shortcut the player brings to Windows is renamed once, when its name only says "Shortcut". One that he allowed to start is left alone: the permission goes by the name.
- Native ports live in the same folder and are not touched ([ports.md](ports.md)).

On Linux a task of the pack brings the newest GE-Proton once a day, not under a game, keeps two of them, and never deletes one that is named in the settings of a game. It writes the fast options of Lutris only where nobody chose.

## Hostile files

A game comes from anywhere. Each reader has a limit, and past it the game has no name: it is still listed and still starts. `ids::open_file` opens regular files only: a pipe named `PARAM.SFO` would hold its reader for ever.

| File | Limit |
|---|---|
| list of discs | 1 MiB |
| `PARAM.SFO` | 1 MiB, 256 entries, 64 KiB for a value |
| file inside an image, icon | 16 MiB, whatever size it claims |
| checksum of a cartridge | refused for a file as large as a disc |

`ids/names.rs` gives Python's answers to the letter: they name settings files and covers that are on the players' disks.

## Disks

Looked at every three seconds. Each disk gets a link `volumes/<label>`, which a tile's `romsPath` may name: it leads to the disk again when the letter or the mount point changed.

| Rule | Failure behind it |
|---|---|
| a link is dropped only if it leads to this disk; a label already taken gets `-<uuid>` behind it | two disks named `ROMS` took each other's link, and ejecting one cut the other |
| at the start, a link that leads to no present disk, or to one under a name that is not its own, is dropped | on Windows its letter was now another disk's, and the console read that one. A disk renamed while GameCore was off loses its old link too: nothing tells the two cases apart |
| a disk is known by its device and its serial | another disk on the same letter between two looks was not seen |
| a real folder at the place of a link is left alone | it holds the owner's games |
| a disk is named by its device in a request | a disk that comes moves the rows of the page |

A disk pulled under a game names the game in `storage:lost`, sent before `storage:removed`, also when the game is suspended. A list that cannot be read is not a departure, and a disk that arrives meanwhile is looked at again.

Corrected in the words for a refused eject on Windows: the Python edition says "Windows is using it" for a file a program has open, and names a driver for a service.

## `gamecore split-systems [--data <folder>] [--apply]`

Gives the games of an old shared tile (`dolphin`, `mgba`, `ryujinx`) to the consoles that replaced it. It prints its plan; `--apply` carries it out with renames on one disk. It never copies, deletes or writes over.

- A game is told by an extension only one console has, else by the only file in its archive, else by the header of the disc. What cannot be told stays, and the old tile with it.
- A save goes with its game or stays with it. So do covers, scraped pictures, metadata, bezels and the settings of one game.
- The hours of every profile follow. A row already there wins. A game that stays keeps its hours.
- What is filed under a game moves first and the game last; when the game or its save cannot move, all of it goes back. Cut short, the next run finds the game where it was, and the hours and bezels of those that had moved.
- The grid is written last, in three writes. Until the last one `config/systems.before-split.json` holds the grid as it was: the next run puts back from it the tiles the cut had taken off. Until that run, the old tile is missing from the screen.
- It refuses while an emulator of these tiles is open: found by its command in `/proc` on Linux, and on Windows by its program, which Windows does not let anybody open for writing while it runs. A program this account may not write is refused as well: nobody can tell. The Windows sign needs the grid to name that program.
- New tiles come from `packs::add_tiles`, the one builder, then take the place of the old one.

## `gamecore import-data <folder> [--to <folder>] [--apply] [--linux-root /userdata]`

A data folder of GameCore on Linux becomes the one of this PC. Written from the script `import-linux-data.py` of the Windows edition.

- **I1** It only plans until `--apply`. The source is only ever read.
- **I2** The layout is the same on both systems: games, saves, covers, pictures, profiles, settings of one game and `playtime.db` keep their place and their date.
- **I3** What is of Linux only is copied to `linux-import/` and not used: `systems.json`, `apps.json`, `session.json`, `addons.json`, `bios-folder.json`, `controller-autoconfig.json`, `catalog.d`, `addons/`, `logs/`, `volumes/`, `emu/lutris/`.
- **I4** A file already in the destination is kept; the one of the source goes to `linux-import/`. `playtime.db` and its `-journal`, `-wal` and `-shm` go together: SQLite plays a journal back into whatever database is beside it, and destroyed the hours of this PC.
- **I5** In the `.json` files of `config/`, paths under `--linux-root` lead into the destination, and the original goes to `linux-import/` first. The file gets its name with its new paths in it. One that an earlier run copied as it was, with another `--linux-root` for example, is changed by the next. Other Linux paths are left and listed.
- **I6** A name this system refuses is changed; two names that become one get a number. Both are listed: hours and favourites are kept by file name.
- **I7** A link is not followed, and a file that cannot be read is left out. Both are listed.
- **I8** A second run goes on: a file with the same size and date, and the same content up to 4 MiB, is done. So is one whose copy is in `linux-import/`. A copy has another name (`.importing`) until it is whole.
- **I9** `playtime.db` is checked after the copy, and the report is kept in `logs/import/`.
- **I10** Refused: a source without `config` or `emu`, two folders one in the other, a disk without the room.

Import before the first start. Afterwards GameCore has a `playtime.db` of its own, which I4 keeps: the old hours wait in `linux-import/`.

## Not proven

- `platform/src/windows/disks.rs` is compiled, not run: list, bus, eject, and a disk moved to another letter need a PC with a USB disk.
- `lsblk` and `udisksctl` are read from recorded answers. No test mounts or ejects a real disk.
- The sign of an open emulator is to be tried on Windows: `may_run` in `split/open.rs`.
