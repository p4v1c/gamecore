# Architecture

| Looking for | Read |
|---|---|
| why it is made so, the rules, the folders | [architecture.md](architecture.md) |
| how to add something | [CONTRIBUTING.md](../../CONTRIBUTING.md) |
| how one feature works | the file of its name in this folder, written with the feature |
| the differences with the Python editions | `contract/differences.d/` |
| the rules that were bugs once | `contract/rules.json`; `node scripts/check-tree.mjs --rules` shows those without a test |

Each feature adds `<feature>.md` here. The folder is the list: no table to keep, no line two people edit.


## What the code corrected

The architecture was written before a line was compiled. This is where it was wrong or silent; `architecture.md` already says the right thing.

| Date | Section | Correction |
|---|---|---|
| 2026-12-24 | 3 | `backend` is a library with a small `main.rs`, so that the tests of `backend/tests/` can build a server |
| 2026-12-24 | 3 | `platform` also uses `serde`, `serde_json`, `sha2`, `regex` and the signals of `tokio`. None compiles C |
| 2026-12-24 | 4 | Each page of `settings/` has its own `routes.rs`, in a folder of its name: `axum` stays out of the logic |
| 2026-12-24 | 4 | `StatusCode` is allowed outside `routes.rs`: a refusal carries its code |
| 2026-12-24 | 5 | `Pack` is always the pack of one system: the `linux` or `windows` block is laid over the common fields before it is read |
| 2026-12-24 | 5 | `ConnectedPad` holds the platform's `PadInfo` with the key, the label and the player. The battery is a list of its own |
| 2026-12-24 | 5 | `packs::tiles` and the play time functions give a `Result`: the page must be able to name the broken file |
| 2026-12-24 | 5 | One event more than in the Python editions: `audio:changed`, for the volume set by another client |
| 2026-12-24 | 6 | One trait more, `PadReader`, for what the SDL thread gives. Sleep is announced by `Sleep::events`; disks are read again by the library |
| 2026-12-24 | 6 | The Windows crate has no `JOB_OBJECT_ALL_ACCESS`: it is written by hand, `0x1F003F` |
| 2026-12-24 | 6 | The names of programs are asked by one function, `platform::command::ask`, which ends one that hangs |
| 2026-12-24 | 8 | The server never makes a missing DATA folder: it is an unplugged disk |
| 2026-12-24 | 15 | `jiff` must be 1.1.1 or later: 1.1.0 can hang when a logger asks the time. Its type is `ZonedDateTime` |
| 2026-12-24 | 15 | Tests also use `tower`, `tokio-tungstenite` and `futures-util` |
| 2026-12-24 | 17 | The contract tests are a folder, `backend/tests/contract/`; a difference may wait for a package with `until` |
| 2026-12-24 | 18 | The numbers of the rules, and their sentences, are in `contract/rules.json`. Where a table had no numbers, the rule's place in it is its number |
| 2026-12-24 | 5 | Functions that features ask each other and the plan had forgotten: `launch::start`, `controllers::request_reprofile`, and in `packs` `every_pack`, `seed_files_present`, `write_seed`, `merge_grid`, `add_tiles`, `remove_tiles` |
| 2026-12-24 | 6 | `Wifi::route_address`: the address shown on the system page is asked of the `Machine`, or the fake PC shows the one of the real PC |
| 2026-12-24 | 7 | A family of blocking work has three threads at most, running or hung. Counting the hung ones alone let one family take all sixteen |
| 2026-12-24 | 7 | The log is written by a thread of its own: a log file on a disk that hangs froze the server |
| 2026-12-24 | 8 | A file that could not be read, unlike a broken one, is never replaced |
| 2026-12-24 | 6 | Copying a file and opening a lock are functions of `files.rs`: neither knows a disk. Windows locks a file only for who may read or write it |
| 2026-12-24 | 4 | `setup/src/windows/win32/` may have `unsafe`: the calls only an installer makes (registry, services, tasks, accounts), behind safe functions |
| 2026-12-24 | 9 | The shell waits a minute, not 8 s, for a server that lives before it cuts the power: a last save may take 15 s |
| 2026-12-24 | 14 | An update moves the entries of the release, not ROOT. The account of the player is checked before the first step |
| 2026-12-24 | 5 | A pack brings its bezel (`bezel.png`): `overlays.json` is the player's and a fresh install has none |
| 2026-12-24 | 7 | Sessions and pads are behind short locks, not tasks with messages: every reader needs the state at once |
| 2026-12-24 | 6 | On a Linux disk that keeps no permissions (exFAT, NTFS, the network) a port needs the list too: every file there has the executable bit |
| 2026-12-24 | 7 | A game does not start when `session.json` cannot be written: the next server would not know of it |

## Not proven yet

- From Linux only `platform` is checked for Windows: `backend` needs the C compiler of Windows, for SQLite and the TLS library. The tests of GitHub build it there.
- `platform/examples/job_adoption.rs` (games adopted after the server died, a rename over an open file) is to be run on Windows: `cargo run -p platform --example job_adoption`.
- Sound on Windows uses `IPolicyConfig`, which Microsoft does not document. The Python edition uses the same.
- Power cuts are ends of a process at named points. That a disk has really written what was flushed needs a real cut.

## How to write here

English, short, tables before paragraphs. Name files as `inline code`, never their number of lines. One fact in one place: link the document that owns it. Every "do not" names the failure behind it. A change of code and its document are one commit.
