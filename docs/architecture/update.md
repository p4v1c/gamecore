# Update

An update may never lose a file of the player, nor leave a PC without a whole version. Code: `setup/src/update/`; what the settings page asks: `backend/src/update/`.

| File | What it does |
|---|---|
| `fetch.rs` | first half, in the server's account: asks GitHub, downloads, checks, waits for the game to end, hands over |
| `apply.rs` | second half, as an administrator: checks again, replaces, starts, looks, goes back if needed |
| `plan.rs` | `<state>/update/plan.json`: what moves, and how far it went. Only administrators write it |
| `swap.rs` | moves the entries, and undoes it from any point |
| `guard.rs` | at the next start of the PC, finishes or undoes what was cut |
| `last.rs` | `<state>/update/last-update.json`, read by `GET /api/update/status` |

## One way to replace, whatever the folder

The program folder is never renamed. The entries of the new release are moved one by one, inside it:

```text
<ROOT>/.update/new       the release, unpacked and checked
<ROOT>/.update/previous  the version before, kept until the next update
<ROOT>/.update/failed    the new one, when it was taken back
```

The architecture (section 14) wanted a rename of the whole folder. On old Linux installs the games are inside it, and on Windows any open file in it refuses the rename: a second way was needed, and it is the one that must never fail. So there is only that one. What it needs:

- `release.json` lists every name at the top of the archive. Only those names move, and none may be a folder of the player (`release::OF_THE_PLAYER`). What nobody knows stays where it is.
- `.update` is on the same disk as what moves: each move is one rename.
- `VERSION` moves last, and comes back with the rest. Today's Linux edition kept the new number on the old code, and never offered the update again.
- Undoing looks at what is on the disk, not at a list of what was done: it can itself be cut and started again.

## When the PC is cut

| `phase` in the plan | At the next start |
|---|---|
| none, or `preparing` | the version before was never touched; what was unpacked is deleted |
| `swapping` | the version before comes back |
| `done` | the new one answered: only the cleaning is left |

`setup/src/update/guard/tests.rs` ends the process at every `crash_point` of the update, in the three layouts (data apart, data in the program folder, the same as a Python edition left it), and compares every file of the player and of the program. A new step between two writes needs its own `crash_point`: the test fails for a point it never meets.

A guard that cannot put things right stays armed and says so in `last-update.json` (`broken`). What it could move is back, and GameCore is started all the same: it may still say so on the TV. An installer that brings a release then repairs the PC: it copies its own version over what is left. An uninstall deletes the plan with the rest.

A return that somebody asks for (`gamecore-setup rollback`) moves nothing when GameCore does not stop. An update refused because of a game keeps the version before the present one, and the way back to it.

## What the TV shows

`SystemSetup::update_notice` covers the screen from before GameCore stops until the interface is back, or the TV would be black for a minute or two.

## What is believed

| Said by | Believed for |
|---|---|
| the archive | nothing, before its signature |
| the player's account, the server, the command line of `apply` | the place of the archive, no more |
| the install record | the folders, the port, the mode |

A release is signed with Ed25519. The signed text names the file, so that a true signature is no use for another one:

```text
gamecore-release-v1\n<asset name>\n<sha256, 64 lowercase hexadecimal>\n
```

`<asset>.sig` holds the 128 hexadecimal digits. `RELEASE_KEYS` in `signature.rs` holds the public half of the owner's key: a release signed with another one is refused. The development key is in the source; only the Cargo feature `development-key` accepts it, and `fake` implies it. That a release build refuses it is a test which runs only without features: `cargo test -p setup --lib signature::`.

The signature is checked twice, the second time on a copy the player cannot change. The `gamecore-setup` that finishes the update is taken from that copy too, and not from the program folder, which the player may write in old installs. A release older than the installed one is refused, although signed: it has the faults it had. One whose `VERSION` is not the tag it was published under is not handed over: it would be offered again for ever.

## What a release holds

`gamecore-ota.tar.gz` or `gamecore-ota.zip`, flat, without links, with `.sha256` and `.sig` beside it:

| Name | |
|---|---|
| `VERSION` | the tag |
| `release.json` | `version`, `system` (`linux` or `windows`), `entries` (every name at the top, itself included), optional `oldest_reader` |
| `bin/gamecore`, `bin/gamecore-setup`, `bin/gamecore-session` | with `.exe` on Windows |
| `shell/GameCore` | with `.exe` on Windows |
| `frontend/dist/`, `catalog/`, `themes/`, ... | what the program reads |

`oldest_reader`: the oldest version that can read what this one writes in the player's folder. `gamecore-setup rollback` refuses to go below it, and to go back to a Python edition: nothing would start it any more.

## Numbers

| | | Why |
|---|---|---|
| New server ready | 180 s | the 60 s of the architecture were shorter than a first start after an update on a slow disk |
| A game still played | 300 s, then the update gives up | the player ends his game, never the update |
| Second half ready to replace | 600 s after it was started, then the first half gives up | unpacking and trying on a slow disk |
| Whole first half | 90 min, then the server ends it | more than all its own limits together, the download's hour included: shorter, the page would say "aborted" of an update that goes on |
| Room | twice the unpacked size | |

At that limit the server ends `gamecore-setup update` alone and not what it started: by then that is the second half, which must live.

## After the update

Over the Python edition for Linux, the server first copies its AppImages (DuckStation) from `.update/previous/bin` to `emulators/`: that `bin/` was in the program folder, and went with it. Xenia stays in `lib/xenia` with its saves, and its tile still starts it there.

Themes and tiles are brought by the server at the first start of a version (`backend/src/update/`, `config/update.json`): made by an administrator, the files would not belong to the player. A theme is replaced only by a strictly newer one, and the one before stays in `themes/.prev/`.
