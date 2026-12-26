# Native ports

A port is a script in the ROM folder of a console (`emu/snes9x/Zelda.cmd`, `emu/rpcs3/Uncharted.sh`) that starts a PC game without the emulator. It can start any program, and files reach that folder over the network, so nothing runs that the owner did not allow on the PC itself.

Code: `backend/src/ports/`, and `platform/src/{interface,linux,windows,fake}/ports.rs` for what differs between systems.

## Which consoles

| Tile | Runs | Needs |
|---|---|---|
| `shadps4`, `switch2` | ports only, on both systems (`"portsOnly": true`) | nothing |
| `switch`, `rpcs3` | the games of Ryujinx and RPCS3, and ports | a port: nothing. A game: the firmware, and for the Switch the keys |
| every other console, and the PC (`lutris`) | its own games, and ports | a port: nothing, not even the emulator |

No pack can prevent a port: `no_pack_prevents_a_port` puts one in the folder of every console, on both systems, with nothing installed. The former tiles of shadPS4 and Eglantine become those of the ports at the first start of this edition. Their games and their saves stay on the disk, and the log says so.

## Who allows

| | Linux | Windows |
|---|---|---|
| file | `.sh` | `.cmd`; a `.lnk` needs the same permission, but its pack starts it |
| permission | any executable bit; on a disk that keeps none, as on Windows | its SHA-256 in `config/native-ports.json` |
| key | the file itself | `<its folder>/<its name>`, lower case: the player's folder can move |

On exFAT and NTFS, which a disk of games often is, Linux shows every file as executable: the bit would allow whatever comes over the network. `linux/ports.rs` names the file systems whose bit is believed; on any other the list decides. There a script can still be changed between the check and the start, because Linux cannot forbid it.

The list is read again at every question and a damaged one allows nothing. `gamecore port` is its only writer; a test reads the sources to keep it so.

## What the rest of the server asks

| Function | Answer |
|---|---|
| `ports::plan` | the launch of a port; nothing when the emulator runs the file; else a refusal that says how to allow it |
| `ports::hold` | a MAME command file or a shortcut, checked again and opened. Keep it until the game ends: nobody can change it on Windows meanwhile. One that is gone is refused |
| `ports::ready` | the log line or the window that says that the game draws |
| `ports::save_folder_name` | `<name>-<8 digits of SHA-1>`, the folder of a profile for one save folder. Those names are on the players' disks: never change it |

`plan` reads a script once and takes every decision, its header too, on those bytes. It gives their hash; `launch` holds the script, computes the hash again and starts only the same.

A script counts only directly in the ROM folder, once links are followed. In the folder of a game it is a file of that game.

A MAME `.cmd` is MAME's own command line, and MAME runs Lua. `mame.rs` lets through a game, its media, `-rompath`, `-bios` and `-ramsize`, and no address of another computer.

## The header

Comments in the first 40 lines: `#`, and on Windows `rem`, `@rem`, `::`.

| Tag | Value |
|---|---|
| `gamecore-saves:` | a folder the game saves in. May be repeated. `~`, `@HOME@`, and on Windows `%APPDATA%`, `%LOCALAPPDATA%` |
| `gamecore-ready-log:` with `gamecore-ready-match:` | a log, and the pattern of the line that says that the game draws |
| `gamecore-ready-window:` | the classes of its window, separated by commas |
| `gamecore-ready-handover:` | `black` or `painted`: what the cover does then |
| `gamecore-ready-handover-sec:` | for how long at most |

The cover waits 90 seconds at most for what a script declares, and 180 for a script that declares nothing.

## `gamecore port`

Without a word it asks one question per waiting file; then `list`, `allow`, `remove`, `add`. It ends with 0, 1 for a refusal or 2 for a line it cannot understand. It shows the file with its control characters and long blanks written out, and allows the bytes it has shown: they are compared again after the answer, because Linux cannot keep others from writing.

On Windows an administrator alone reads `session.env`, which says where the player's folder is, so the command starts itself again with that right and waits.

`add <game>` downloads one of `command/recipes.json`, pinned by its SHA-256 on its project's page. The recipes are for Windows: Linux has none. `ports/.receipts/<id>.json` names what the archive brought, and only that is ever replaced or deleted. The script is compared with what is at its place before the download and again after it. A receipt without a hash is an install that was cut: the next run does it all again. A port that needs the Visual C++ library gets it as an emulator does, by `emulators::install_cpp_runtime`.

Not tried on a real Windows: the shortcut reader, the held file and the second window. They are compiled only.
