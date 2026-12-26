# Installing emulators

`backend/src/emulators/` downloads, installs, updates and removes the program of a pack. The interface (`routes.rs`, `queue.rs`) and `gamecore emu` (`emu.rs`) run the same `commands.rs`.

## One command

`commands::install`, for each pack asked:

1. `packs::seed_files_present`: which settings files are already there. Those are the player's.
2. the program (`programs.rs`),
3. `packs::write_seed`, which leaves those files alone,
4. the tile, then the folder for the games.

A failure is one line, `[gamecore-emu] FAILED <id>: <reason>`, and the next pack goes on. The installer moves its bar with `installing <label> (n/m)`. Do not change these two forms.

"Reconfigure" is step 3 without a list of files to leave alone. "Remove" takes the tile off; `gamecore emu remove <id> --files` deletes the program too, unless a tile still needs it.

## Where a program comes from

| `install.provider` | How | Written by |
|---|---|---|
| `github`, `url`, `retroarch` (Windows), `github-asset`, `github-archive` (Linux) | download into `<DATA>/emulators/` | `parts.rs`, `builds.rs`, `web.rs`, `archive.rs`, `store.rs` |
| `flatpak` | `flatpak install --user` | `platform/src/linux/packages.rs` |
| `pacman` | the root helper, by the name of the pack | the same |

A `Part` is one download in one folder with one receipt. RetroArch is two: itself, and the core of the console. So the second console of RetroArch downloads its core only. RetroArch deletes `info/core_info.refresh` at its first start: that file alone is not missed, or each install over would fetch 200 MB again.

**Flatpak is installed for the player's account, not for the whole system.** The server is a system service without a session, and polkit refuses a system-wide install to it. Removing and updating find the application wherever it is. One that was installed for the system by a former edition cannot be updated by the server.

**Checksums.** GitHub gives a hash for most files, a pinned file has it in the pack or in the code, a core has the CRC of its index. When there is none, the install says so and goes on over https. `web.rs` only talks https, to the host named and the hosts GitHub sends to. Requests say `emulator-installer/1.0`, a neutral name kept from the Python editions, also to the host GitHub sends a download to.

## A power cut never leaves half an emulator

`store.rs` keeps the format of the Windows edition in Python, on both systems:

```
emulators/
  .downloads/  .staging/<name>/        thrown away at each start
  .prev/<name>/journal.json, files/    only during a change
  .receipts/<name>.json                which files are ours
  .receipts/flatpak.<app id>.json      GameCore brought this one: the uninstaller may take it away
```

1. The archive is unpacked in `.staging` and looked at. If the program is not in it, nothing has moved.
2. The journal is written, then the old files move to `.prev` and the new ones take their place.
3. The receipt is written, then the journal goes away.

A journal that is there at the start means a cut before the end of step 3: the old files and the old receipt go back, also when the new receipt was written. Without a journal the new version stands, and only the cleaning is finished. `emulators::recover` does it beside the server, `Store::open` before every command. `store/tests.rs` kills a real process at each of these points.

Files that are not on the receipt are the player's (saves, settings): an update and a removal leave them. Where a folder of the player's has the name of a file of the archive, the install is refused before anything moves: a folder holds more than what an archive brought.

## Archives

`archive.rs` reads zip and 7z. Names that lead out of the folder on **either** system are refused (`..`, `C:x`, `CON`, `a:b`, a name that ends with a dot), links too, and there are limits on the number of files, their size and the memory. The files are written one after the other and flushed together at the end, before the swap relies on them. The files an archive marks as programs may run once unpacked.

**Decision P7: `sevenz-rust2` stays, `7zr.exe` is not needed.** Tried on RetroArch 1.22.2 (LZMA2 with BCJ2, 202 MB): 14 808 files, each with the same SHA-256 as the output of 7-Zip 26.02. To try a new version by hand, see the ignored test of `archive/tests.rs`.

## What differs from the Python editions

- Linux: AppImages and archives have receipts, so they can be updated, removed and repaired. A half-written file never takes the final name.
- `catalog:done` has a `message` on both systems, and `GET /catalog` has `present` and `version` on both.
- Nothing from a pack is run. `packages`, the USB rules and `hostAccess` (`uinput`, `gamemode`) are asked of the root helper once the program is there, for the pack and for the one whose emulator it runs on; an error is told and the install goes on. They are taken back when the program is deleted, unless a pack on the grid still needs them (`privileged.rs`). `sandbox` is the override of the Flatpak, reset when the application goes.
- `postInstall`, `files`, `services`, `sources`, `secrets` and `hostAccess.ptrace` belong to the Python editions: what they did is code of the pack, in `after_install` and `background`. They are unknown fields in a pack of the release; in the owner's folder they are left out, and the pack works without.
- Root only does what its helper knows, by the name of the pack, from its own copy of the catalogue.

## To add a provider

Add its variant to `packs::Install`. If it is a download, give its `Part` in `parts_of` and its address in `builds.rs`. If the system installs it, add a `PackageSource` and answer it in `platform/src/*/packages.rs`.
