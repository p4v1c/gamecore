# GameCore: the architecture

Written before the code, corrected as the code proves it wrong. What was corrected, and why, is in [README.md](README.md).

Words used here: **ROOT** is the program folder (`GAMECORE_PATH`), **DATA** the player's folder (`GAMECORE_DATA`), **L** Linux, **W** Windows, **present** the two Python editions this one replaces. "Spec 05 §1.3" is a chapter of the description of those editions that was made before the port. **That description is not in this repository**: the number is a mark that joins a test, a rule and a recorded difference, and tells where a sentence comes from. What it said is here: the rules that were bugs once in `contract/rules.json`, under the same numbers (`05 R12`), the answers of every route in `contract/recordings/`, and how each part works in the document of its feature. The areas: 01 server, 02 library, 03 media, 04 profiles, 05 launch, 06 controllers, 07 packs, 08 system, 09 shell, 10 interface, 11 install.

**Honesty.** Figures marked *target* are goals. What must be tried before it is relied on is in section 19, with what was found.

When two goals collide, the order is: a save, then the session (the player keeps a working screen), then latency, then memory, then beauty of the code.

## 1. Decision table

| # | Decision | Why | Rejected |
|---|---|---|---|
| D1 | One repository, the present top-level names kept (`backend/ frontend/ electron/ catalog/ install/ docs/ scripts/`), plus `platform/ setup/ helper/ themes/ contract/` | The structure of the Python editions is kept: people find things where they were | `crates/` with everything inside (B): hides the backend one level down for no gain |
| D2 | Four Rust packages: `platform`, `backend`, `setup`, `helper` | Each has a reason to be apart (section 3). `setup` runs elevated and while the server is dead or replaced | installer inside `backend` (A): the elevated program would carry the whole server. One package per feature: features call each other all the time. `xtask`: Node is needed anyway |
| D3 | OS code only in `platform/src/{linux,windows,fake}` and `setup/src/{linux,windows}`, same file names in each | One obvious place per system, held by the compiler and by a check | `cfg` spread in the features |
| D4 | Traits for what acts on the PC, plain functions for files | Traits have three real implementations; file code is harmless in a temporary folder | one style for all; async traits |
| D5 | tokio with 2 workers, blocking OS calls on a bounded pool with a time limit | the emulator needs the cores; a blocked call must not stop the TV | one worker per core; async in `platform` |
| D6 | One owner for sessions, one for pads; everything else a short lock | today's hard races are there | actors everywhere; global variables |
| D7 | `axum` 0.8, `rusqlite` with SQLite inside, `ureq` | small, maintained, same version on both systems | `reqwest`, `sqlx`, an ORM |
| D8 | Same data files, names, keys; no conversion; no WAL | a player can go to this edition and back | a database for settings |
| D9 | An unreadable file is never treated as empty and never overwritten before it was copied aside | the present code can lose settings this way | defaults written over it |
| D10 | `session.json` written **before** the spawn, games are nobody's children | no moment where a game runs and nobody knows it | written after the spawn |
| D11 | One function ends a session, for every way of closing | saves in memory and late saves are lost by second paths | a kill per caller |
| D12 | Packs are data; one that needs code has it beside, in Rust, compiled in the program ([packs.md](packs.md#with-code)) | 28 generators are 12 behaviours; the code is compiled with the release, and nothing in a pack of the owner or of the signed channel can run, so trust is simple | Python, scripts, WebAssembly, plugins |
| D13 | Proof packs `nes` and `ppsspp` | one hard (pads, seed, RetroArch), one plain; `nes` has 20 byte-exact scenarios | more packs: they come after |
| D14 | Pads read with **SDL2** on both, one thread, events | the present Windows reader is SDL2 and proven; on Manjaro the `sdl2` package is `sdl2-compat`, which runs on SDL3, so the same calls work | SDL3 for the reader (A): new behaviour on Windows for no gain. evdev and SDL side by side: two readers to keep. evdev stays the way back (section 19) |
| D15 | SDL loaded at run time, about 25 functions declared by hand | the probe must open the library of each emulator by path anyway; nothing to install to build | `sdl2` and `sdl3` crates |
| D16 | Keep React 18, the four themes and SDK 12; make them lighter | 777 tests and a public SDK are worth more than a smaller library | rewrite, Slint, egui; Preact only if the budgets are missed |
| D17 | Keep Electron, one app with flags, 31 to 45 | Discord with screen sharing by pad works nowhere else today; 31 lost support in January 2025; 45 is supported until April 2027 | Tauri, WebView2, CEF |
| D18 | One update design, the Windows one: new folder, check, rename, health check, automatic return, guard at start-up | survives a power cut; removes five Linux faults (spec 11 §7) | `rsync` in place |
| D19 | Releases signed with Ed25519, checked by the program and by the root helper | on Linux an update brings files that root installs; a checksum given by the player's account proves nothing | SHA-256 alone (A) |
| D20 | Root helper in `/usr/lib/gamecore/`, owned by root, closed list of verbs, allowed names from a root-owned copy | closes the present hole where writing as the player gives root (spec 07 §8) | sudo on programs the player can write |
| D21 | One wizard, served by `gamecore-setup` and shown by the shipped shell | one language, works with a pad | Qt and PyInstaller. Way back: questions in the terminal |
| D22 | Reference = answers of the present servers, recorded once in the VMs and replayed by `cargo test` | "all features kept" becomes a figure | Python in CI; comparison by reading |
| D23 | One command to develop: `npm run dev`, a fake PC, port 18765, sandbox data | Node is needed by the interface in any case; 50 lines of Node cost less than a package | `cargo dev` (A); port 8766 (B): too near the real one and the addons' range |
| D24 | `regex` only, no look-ahead | linear time: a pack cannot hang a launch. The two packs that looked ahead say it otherwise ([packs.md](packs.md#different-from-the-python-editions)) | `fancy-regex` |
| D25 | Covers encoded by libwebp through the `webp` crate | `exact`, method 4 and the ICC profile must survive, and the result must be smaller than the PNG (spec 03 R3) | the encoder of `image`: may compress less |
| D26 | `sevenz-rust2` for `.7z` | pure Rust, reads LZMA2, BCJ and BCJ2; the pinned `7zr.exe` disappears | `7zr.exe`: kept as the way back if RetroArch's archive fails |
| D27 | Logs by our own small writer behind the `log` crate | sections, format and rotation are ours in any case | `tracing` |
| D28 | WMI called through the `windows` crate | `wmi` 0.18.4 asks for `windows` below 0.63: two copies of a very large crate | `wmi` |
| D29 | Caddy kept | phones already trust its certificate | TLS in the server |
| D30 | Python fetched only when a first addon is installed | addons are a public contract, GameCore itself needs none | Python always; addons dropped |
| D31 | Where both systems differ only by history, both get one rule, normally the later Windows one (section 9) | one behaviour to test | two behaviours kept |
| D32 | This edition is not offered as an update to installed PCs until the packs they use are ported (all are, since 2026-12-26) and the owner says so | a player would lose consoles | automatic move |

## 2. Folder tree

```text
gamecore/
  Cargo.toml  Cargo.lock  rust-toolchain.toml  .cargo/config.toml
  package.json              npm run dev | check | package   (no dependency)
  VERSION  CHANGELOG.md  CONTRIBUTING.md  LICENSE  README.md
  platform/                 ALL code of the server that talks to a system
    src/lib.rs              Machine, real(), fake()
    src/interface/          what a system must offer: one file per concern
    src/linux/  windows/  fake/        the same file names
    src/files.rs            plain functions on files, both systems
    src/sdl/                pad reader and probe, same on both
  backend/                  the program `gamecore`: every feature, no OS code
    src/                    section 4
    data/                   gamecontrollerdb.txt, known_bios.json
    tests/                  contract/, pipeline.rs, power_cut.rs
  setup/                    `gamecore-setup`: install, update, uninstall, session, addons
    src/{engine,record,settings,release,swap,guard,addons,wizard}
    src/linux/  windows/    ordered steps, session, one file per concern
  helper/                   `gamecore-helper`: Linux, root, short
  frontend/                 React interface
  electron/                 the shell: interface/ browser/ discord/ tv/ test/
  themes/                   jelly orbit shelf summer _skeleton
  catalog/                  one folder for each console, emulator or application
  install/                  Caddyfile, linux/ (units, rules, session), windows/ (tasks, icon)
  contract/                 sandbox maker, recorder, recordings/{linux,windows}, differences.d/, untested.d/
  scripts/                  dev.mjs check.mjs check-tree.mjs install.mjs package.mjs next-version.mjs measure.mjs
  docs/                     architecture/ (same numbers as today), themes/, SECURITY, TESTING
  .claude/skills/           the present gamecore-* skills, one copy, for Rust
  .github/workflows/        ci.yml release.yml verify-catalog.yml
```

On the player's disk themes are still delivered in `<DATA>/config/themes`: only the repository changes.

## 3. The four packages

| Package | Produces | Depends on | Rules |
|---|---|---|---|
| `platform` | library | no package of ours; small pure crates and tokio's signals | the only place with `unsafe`, `windows`, `zbus`, `x11rb`. **No crate that compiles C**, so that `cargo check -p platform --target <the other system>` works without its tools |
| `backend` | a library and the program `gamecore` | `platform` | `#![forbid(unsafe_code)]`, no `cfg(target_os)`, `cfg(windows)` or `cfg(unix)` |
| `setup` | `gamecore-setup`; on W also `gamecore-session`, the same library linked without a console | `platform` | OS code only in its two folders; calls `gamecore emu` for emulators instead of linking the backend |
| `helper` | `gamecore-helper` (L) | `rustix`, `serde_json`, `sha2`, `ed25519-dalek`, `tar`, `flate2` | target under 600 lines, no network, no async, reads no path given by the player |

Subcommands:

| Command | Use |
|---|---|
| `gamecore serve` (default) | the server |
| `gamecore emu <list, install, update, remove, configure, ...>` | the present `gamecore-emu` (spec 07 §1.12) |
| `gamecore port <...>`, `split-systems`, `import-data` | owner's commands (spec 02 §1.11, 1.12) |
| `gamecore probe-sdl <question> <library>` | short process: a foreign library that crashes does not take the server |
| `gamecore probe-joysticks` | short process: the numbers Windows gives to the pads. In one that lives on, DirectInput misses the new ones and crashes on those that left |
| `gamecore share-sound --exclude <pid>` | sound of the PC without Discord |
| `gamecore check-packs [folder]`, `build-media-index`, `auth-reset`, `release-power` | checks and repairs |
| `gamecore fake-game` | only with the feature `fake`: the game of the sandbox and of the tests |
| `gamecore-setup install, update, uninstall, mode, addon, wizard, guard` | one engine |
| `gamecore-session run, curtain, desktop` (W) | supervisor, start-up curtain, trip to the desktop |

The present names other programs call stay, with their exit codes: `gamecore-addon`, `gamecore-emu`, `gamecore-app`, `gamecore-session-select`, `gamecore-shell`, `gamecore-port`. They are two-line scripts (`.cmd` on W).

Arguments are read by hand from `std::env::args`: few subcommands, no need of `clap`.

## 4. The backend: one folder per feature

| Folder of `backend/src/` | Holds |
|---|---|
| `main.rs`, `app.rs`, `boot.rs` | subcommands; `App`; start and stop order |
| `server/` | address, guard, route table, static files, cache rules, websocket, readiness, background tasks |
| `foundation/` | `paths, json_store, database, events, errors, logs, download, worker, text` (Python-exact rules) |
| `library/` | grid, listing, disc images, pictures and logos, external disks, split, import, `ids/` (what a game says about itself) |
| `ports/` | native ports and MAME command files |
| `media/` | covers, encoding, manifests, metadata, prefetch, clips, `sources/`, `matching/` |
| `profiles/` | profiles, playtime and its repair, saves per profile, per-game settings, late saves |
| `launch/` | pipeline, gates, sessions, ending, cover, adoption, recovery |
| `bezels/` | bezels and their routes (L) |
| `controllers/` | roster, slots, reconcile, gestures, activity, battery, wizard, mapping base, names, profiling |
| `packs/` | schema, loader, merge, tiles, seed, `pads/`, `formats/`, signed channel |
| `emulators/`, `bios/` | installing programs, receipts, journal; BIOS check and folder |
| `power/` | standby, rest mode, sleep and wake, idle timers, power off |
| `settings/` | `audio display bluetooth wifi portal usb home_network` |
| `auth/ themes/ addons/ logs/ discord/ system/ update/` | as their names; `logs/` holds the log routes (the writer is in `foundation/`), `system/` is sysinfo |

Inside every feature folder:

| File | Holds | Must not |
|---|---|---|
| `mod.rs` | ten lines at most saying what the feature does and owns; the functions other features may call; `routes()`; `State` | hold logic |
| `routes.rs` | read the request, call, answer | decide |
| the others | one concern each: `late_saves.rs`, `suspend.rs` | import `axum`, but for `StatusCode` |

A page of `settings/` is a file with its routes beside it: `settings/audio.rs`, `settings/audio/routes.rs`, `settings/audio/tests.rs`.

Decisions are pure functions taking facts and returning a value; reading and writing are at the edge. A feature calls another only through the functions of its `mod.rs`.

**"Where is...?"** (also in `CONTRIBUTING.md`)

| To change | Open |
|---|---|
| a route or a decision | the feature's folder |
| how Linux or Windows does it | `platform/src/<system>/<concern>.rs` |
| a path of the player's folder | `backend/src/foundation/paths.rs`, the only module that joins a path to a root |
| an emulator | `catalog/<id>/pack.json` |
| the code of an emulator | `catalog/<id>/pads.rs`, `hooks.rs` |
| a screen; the look; a window or the HUD | `frontend/src/`; `themes/<name>/`; `electron/` |
| an install step | `setup/src/<system>/<step>.rs` |

## 5. Core types

Used by every feature: a change to them is a change to all, made in a commit of its own.

```rust
#[derive(Clone)] pub struct App(Arc<AppParts>);
pub struct AppParts {
    pub paths: Paths, pub machine: Machine, pub db: Database, pub events: Events, pub http: Downloader,
    // one field per feature folder, of type <feature>::State, empty at first
    pub library: library::State, pub packs: packs::State, pub launch: launch::State, /* ... */
}

/// Every error of the backend. Codes and sentences are those of the specs.
pub enum Error {
    Refused { status: StatusCode, detail: String },  // shown to the player as it is
    Failed(anyhow::Error),                           // logged once with its chain; the page gets a plain 500 sentence
}

/// What a settings file gave.
pub enum Loaded<T> { Missing, Good(T), Unreadable(String) }
/// What the system could say about a window.
pub enum Look<T> { NotYet, Unreadable, Got(T) }

pub struct SystemId(String); pub struct PackId(String); pub struct ProfileId(String); pub struct RunId(u64);
```

- Answers of errors stay `{"detail": "..."}`, those of axum included: `JsonBody`, `Query` and `Path` of `server/` replace its own. Calls that answer 200 with `ok: false` today keep it (controllers, profiles).
- `platform` has its own small enum (`Unavailable, Denied, TimedOut, Other`). It never speaks to a player: the backend writes the sentences.
- `Event` is one `enum` in `foundation/events.rs` holding **all** names of the specs with their fields, so everything sent on `/ws` is read in one place. The addons' own events pass as `Event::Addon { name, data }`; a name containing `:` is refused with 400, so an addon cannot imitate GameCore.
- No global variable except the logger: a test builds an `App` on a temporary folder and a fake PC.
- URLs with keys have a type whose display hides `devid devpassword ssid sspassword apikey`.

## 6. The system boundary

```rust
pub struct Machine {
    pub processes: Arc<dyn Processes>, pub game_windows: Arc<dyn GameWindows>,
    /* one field per row below */
    pub bezel_window: Option<Arc<dyn BezelWindow>>,  // Linux and fake
    pub capabilities: Capabilities,                  // data, sent in /sysinfo
}
pub fn real() -> Machine;
pub fn fake(sandbox: &Path, as_system: Os) -> Machine;
```

The contract of a trait is the comments of its file in `platform/src/interface/`.

| File (in `interface/ linux/ windows/ fake/`) | Trait | Holds | Linux | Windows |
|---|---|---|---|---|
| `processes.rs` | `Processes`, `Tree` | start, freeze, end and find again all the processes of a game | process group, `/proc`, Flatpak | Job Object, no kill on close |
| `game_windows.rs` | `GameWindows` | the windows of a game: seen, raised, put aside | X11, XComposite | Win32 |
| `desktop_access.rs` | `DesktopAccess` | whether a game could be seen, and what it needs in its environment | finds the display and its rights | launch blocker |
| `bezel_window.rs` | `BezelWindow` | the picture around a game | X11 | absent |
| `ports.rs` | `Ports` | which scripts the owner allowed, and how one is started | executable bit; hash list on a disk that keeps no permissions | hash list, file held open |
| `disks.rs` | `Disks` | external disks: list, mount, eject | `lsblk`, `udisksctl` | volume API |
| `pads.rs` | `PadFacts`, `PadReader` | `battery_of, is_ignored, sdl_hints`; the reader gives `PadInfo` and `PadEvent` | sysfs, exact percent | SDL level |
| `programs.rs` | `Programs` | `expand, launcher, is_being_written, safe_file_name` | Flatpak folders, `PATH` | `emulators` folder, 8.3 names |
| `packages.rs` | `Packages` | install, update and remove a program | helper | none |
| `screen.rs` | `Screen` | screen, activity, saving, idle timers, `wait_until_lit` | DPMS, screen saver | power plan, execution state |
| `sleep.rs` | `Sleep` | suspend, whether it is announced (`announces_suspend`), model, events, wake rights and reason, `disconnect_pads`; a `WakePad` says if it `is_wired` | logind | S3 and Modern Standby |
| `power.rs` | `Power` | shut down, restart; whether the desktop is another session (`is_desktop_apart`) | helper, `systemctl` | `shutdown.exe`, session supervisor |
| `audio.rs` | `Audio` | outputs, volume, the programs that play and their levels | `wpctl`, `pw-dump` | Core Audio |
| `display_modes.rs` | `DisplayModes` | resolutions and rates | `xrandr`, `kscreen-doctor` | `ChangeDisplaySettingsEx` |
| `bluetooth.rs` | `Bluetooth` | search, pair, connect, forget | BlueZ by D-Bus | Bluetooth API |
| `wifi.rs` | `Wifi` | networks, join, radio, adapters, home network | `nmcli` kept | native Wi-Fi |
| `usb.rs` | `Usb` | `inventory` | sysfs | SetupAPI |
| `sound_capture.rs` | `SoundCapture` | `record(own, out)` | PipeWire | process loopback |
| `window_driver.rs` | `WindowDriver` | the windows of one program, laid out and its menus pressed, for a pack's session | X11, accessibility bus (AT-SPI) | Win32, UI Automation |
| `stylus.rs` | `Stylus`, `StylusDesk` | a finger and an arrow for each player, and which mouse moved | uinput, evdev, X11 | synthetic pointers, Raw Input, a mouse hook |

Plain functions of `platform/src/files.rs`: `write_atomically, replace_file, read_shared, copy_file, copy_atomically, make_private, link_dir, is_link, link_target, unlink_dir, is_same_disk, disk_space, long_path, path_for_emulator, path_identity, names_another_place, lower_priority`. `platform/src/roots.rs` finds ROOT, DATA and the state folder, for `backend` and `setup`.

Rules:

1. **Methods block.** The backend calls them only through `worker::run(limit, || ...)`. Every method also has a limit inside, because a blocked thread cannot be stopped.
2. What happens by itself arrives as `SystemEvent` on a bounded channel: sleep coming (with a `SleepHold`; dropping it lets the PC sleep), wake, volume gone, display changed.
3. "Could not tell" is an `Err`, a `None` or a `Look`, never `false` or an empty list.
4. No policy in `platform`, and no system name in the backend: a difference is data in `capabilities`.
5. Words are ours: `SleepModel::ModernStandby` yes, `HRESULT` no.
6. `unsafe`: one call per block with a `SAFETY:` line.

## 7. Runtime

| Piece | Runs on |
|---|---|
| HTTP, websocket, timers, state machines | tokio, 2 workers; nothing blocking, no file read |
| Files, SQLite, downloads, every `Machine` call | blocking pool of 16, always by `workers.run(family, limit, closure)`. A family holds three threads at most |
| Slow families | a semaphore each: picture encoding 1, Argon2 1, installs 1, media downloads 2. They can never take the last threads |
| SDL | one named thread, waiting for events. The only one that calls SDL |
| Windows callbacks | Windows' own thread and one message window; they push to a channel and answer sleep in the time given |

A call that passes its limit is abandoned, counted and logged, and one that had not begun by then never runs; while three of one family are blocked, that family answers "busy" at once. What may hang for good (a foreign SDL, `nmcli`, `kscreen-doctor`) is a process, which can be killed.

**Owners**

| State | Owner | Shape |
|---|---|---|
| Sessions, launch gate, run numbers | `launch/sessions.rs` | a short lock: every change is one call, of one piece. Slow work runs outside and comes back with its `RunId`; an answer for a finished run is dropped |
| Pads, slots, gestures, profiling footprints | `controllers/roster.rs` | a short lock, never held over a call to the PC; readers get a snapshot |
| Placement of saves | `profiles/placement.rs` | one async mutex held for the whole move |
| Standby and rest mode | `power/standby.rs` | one task |
| Installs | `emulators/queue.rs` | one queue, one at a time |
| Settings files | `foundation/json_store.rs` | one store per file |

Any other lock is never held over an `await` (clippy `await_holding_lock`).

**Late workers (invariant).** Work with a budget gets a `Deadline`. It is checked just before the rename, and the launch keeps that check and the spawn under the same lock: a late worker can never write under a running game.

**Bus.** `tokio::sync::broadcast`, 256 places, each event turned into JSON once. A client that takes nothing for 2 s, or falls behind, is closed; it reconnects and first receives the present state (spec 01 §2.10).

**Clocks.** `Instant` for budgets only. It stops during a Linux sleep and may not on Windows, so nothing compares an `Instant` across a sleep; the power task gives a wake number.

**Start** (spec 01 §1.1): database; adoption of a running game; release of saves left placed by a cut (never under an adopted game); **then** the port opens; then side by side catalogue, pads, disks, network; three minutes later the update channel and cover clean-up. The port opens after adoption so that nobody is told "nothing is running" over a live game. (B opened it first and answered 503: every other route would have to wait too, for a few milliseconds.) `/api/ready` keeps its present meaning.

**Stop**: refuse new work, finish the writes, write `session.json`, close the sockets, 3 s at most. The game goes on. "Power off" and "leave GameCore" call the ending function first.

**Steps.** Each step of the start and of the stop runs alone: one that fails or panics is logged and costs that step only. The limit of a stop is one, for everything.

**Log.** A thread of its own writes the files, behind a queue of 1024 lines: a disk that hangs costs lines, which are counted, and never the server. A panic is written there too.

**Background tasks** are one table in `server/background.rs`. One that panics is logged and started again after 1 s, 5 s, then 60 s. An HTTP handler that panics answers 500 (`panic = "unwind"`). `unwrap`, `expect` and slice indexing are refused by clippy outside tests.

**Supervision**

| Dies or hangs | Seen by | Then |
|---|---|---|
| server | L systemd (`Type=notify`, `WatchdogSec=30`, `KillMode=process`, `Restart=always`); W `gamecore-session`, `/api/ready` every 10 s, three failures, none across a wake | restarted, adopts the game |
| shell | the present supervisor rules (3 s L, 5 s W, slower after 5) | home again, "Playing" bar kept |
| emulator | the tree watcher | `game:finished` with the present sentence |

## 8. State on the player's disk

**The files stay as they are**: names, folders, keys and formats of the Python editions. The document of each feature lists its own.

`JsonStore<T>`, one per file:
- kept in memory as `Arc<T>`; a change is clone, change, write to disk, then publish. A failed write changes nothing in memory;
- unknown keys and their order are kept (`#[serde(flatten)]`, `preserve_order`);
- values are checked and brought into range on load **and** on save;
- a file changed from outside is noticed by date and size at the next read;
- `Unreadable`: the last good value is used, or the defaults. A file that is not the expected JSON is copied to `<name>.broken-<time>`, for this account only, before the first write replaces it. One that could not even be read, or whose disk is unplugged, may be good: it is tried again at each call, and a change is refused until then;
- a store of a secret is made by `JsonStore::new_private`;
- `systems.json` keeps its present 500 that names the file.

`write_atomically`: temporary file in the same folder, flush, rename, flush of the folder (L); on W the rename is tried again after 0.1, 0.4 and 1.5 s. It is the only way to write player data: `check-tree` refuses `fs::write` and `File::create` in `backend/src` outside `foundation/`. What a cut leaves is named `.*.gamecore-tmp`: `files::remove_leftovers` deletes those older than an hour. The start does it for `config/`; a feature that writes elsewhere does it for its own folders.

**Database** `playtime.db`: present tables and text dates (Python ISO form with `+00:00`), `rusqlite` bundled, one connection behind a mutex, present journal mode (**no WAL**: the Python edition must still open it), `synchronous=FULL`, opened again after an error because its disk may be back. `PRAGMA user_version` and one file of migrations. The never written `sessions` table is not created, and left alone where it exists.

**Media index** (LaunchBox, 234 MB): opened read only when first needed, closed after 60 s unused, small cache; rebuilt into a new file, then renamed.

**Game lists**: one list per system in memory, valid while the dates of its folders and of its descriptors (`.m3u`, `.cue`) are the same; 10 s at most on exFAT and network disks. A launch always looks at the file itself. No other cache without a measure.

**Must stay byte-compatible** (each has a test with a file made by the Python edition): `auth.json`, `auth_secret` and the session cookie; `.primary.json`; the SHA-1 port folder names; both layouts of `session.json`; `theme.json` absent against `null`; `controller_map`, `pergame.json`; the first-value notes of the display and power plans, which are never overwritten; the Windows receipts and unfinished journals; both install records. Old pad files in `~/.local/share/gamecore` are still read.

**Exact Python rules** live in `foundation/text.rs` and `media/matching/`: `stem`, double suffix, `normalize`, `SequenceMatcher.ratio` (written by hand; no string-distance crate gives the same number). Checked against a table of answers made by Python.

## 9. One behaviour for both systems

| Subject | Rule on both |
|---|---|
| Tile of an application already suspended | resumes its own copy |
| Adopted sessions | watched, and their play time recorded |
| A window not yet there | `NotYet` keeps waiting; the union of the windows' areas is measured |
| `game:presented`, `POST /games/interface`, `POST /standby/desktop` | exist on both |
| Saves at the end of a game | 15 s budget; `emptySave` and `default` in one schema |
| Disk pulled out or plugged | events, toast and HUD |
| MAME command file | at most 4096 bytes |
| Closing everything | `POST /power/close-games` gives `{"survivors": [..]}`; `/power/close` stays as another name for it |
| `/sysinfo` | gains `web`, `platform`, `capabilities {bezels, restMode, wifi, desktop}` |
| Catalogue | `message` in `catalog:done`; `present` and `version` in rows; `failed` in `/update/status` |
| Installing | Windows' receipts and journal; 1900 s without a line at most |
| Pad browser and Start+Select | the browser gets 10 s to close itself |
| Stays different on purpose | order of a suspend (W raises the interface first, L freezes first); battery detail; sleep models; rights |

**Faults of the present code are corrected, not copied**. Each gets a test and a line in `contract/differences.d/`.

## 10. The launch and the saves

One pipeline, `launch/pipeline.rs`, with the steps of the Python editions in the same order ([launch.md](launch.md)); facts that do not depend on each other are read side by side.

1. Claim the gate and a `RunId` in one step.
2. Refusals: `launch/preparation.rs`, `check`.
3. Place the profile's saves. A ledger on disk names the placement **before** the first file moves. A failure refuses the launch.
4. Per-game settings, pads (wait, then profiling), behaviours of the pack. Changed files are written as a set: if one fails, the others go back.
5. Write the intent in `session.json`, spawn, complete it.
6. Watch the tree and the windows; cover; `game:presented`.

**Ending**, `launch/ending.rs`, the only one: thaw, ask to close (`savesOnClose`, 6 s), wait for `lateSave` (15 s), end the tree, read the play time, release the saves, forget the session. Called by close, by sleep, power off, update, uninstall and leaving the console.

Not promised, and never to be written in a manual: a save still in an emulator's memory at a power cut or at a sleep GameCore did not ask for.

**Settings window of an emulator** uses the same gate and places the saves too (faults X4 and X5 of spec 04).

## 11. Pads

- One SDL2 thread gives `PadEvent {Button, Axis, Unmapped, Raw, Gone}` and snapshots `PadInfo` (spec 06 §5.3). Named buttons, not evdev numbers.
- Library: `SDL2.dll` shipped beside the program on W, `libSDL2-2.0.so.0` on L (package `sdl2` or `sdl2-compat`). `SDL3` (`SDL3.dll` shipped, `libSDL3.so.0`) is used only by the probe, for the names SDL3 emulators show.
- Hints are one list per system, the same for reader, probes and games: RAWINPUT, WGI and rumble off on W.
- Mapping lines are filed with a zeroed name checksum on both (to be measured on L).
- The reader lowers nothing and is never lowered: it must see the PS button behind a game.
- Way back on L, if one of the five checks of spec 06 §5.4 fails: an evdev reader in `platform/src/linux/pads.rs` giving the same `PadInfo` and `PadEvent`.

## 12. Packs

`catalog/<id>/`: `pack.json`, `logo.png`, `art/`, `seed/` (`seed/linux`, `seed/windows` where they differ), `tests/fixtures/`; `pads.rs` and `hooks.rs` when it needs code, compiled in the server. Nothing in the folder of a player's pack is run.

- The Rust structs **are** the schema: `deny_unknown_fields`. `check-packs` names each fault of a folder of packs.
- Fields that differ are in `linux: {}` and `windows: {}` (`install, launch, config, bios.dir, perGame.path, sandbox, packages, hostAccess`). No block for a system: the pack does not exist there. A flat field of an old local pack is read as the block of the running system; its old `launch.args` is recognised by `launch.formerArgs`.
- An unknown field or name skips the pack at load, with a reason. Never at launch.

| Field | Names |
|---|---|
| `controllers.strategy` | `retroarch`, `none`, `own`: the `pads.rs` of the pack |
| `install.provider` | `github`, `url`, `retroarch` on Windows; `flatpak`, `pacman`, `github-asset`, `github-archive` on Linux |
| `launch.kind` | `program`, `retroarch` |
| `hooks` | `true`: the `hooks.rs` of the pack ([packs.md](packs.md#add-an-emulator)) |

Pad behaviours are functions from text to text: `generate, release, capture, restore`. The engine reads, checks the deadline and writes, so a behaviour cannot write elsewhere or late. The trait is `PadCode`; the code of an emulator is in the folder of its pack.

**Rights.** One list of privileged fields (`packages, hostAccess, sandbox, udevRule`, and those of the Python editions that nothing does any more), taken out of every pack that did not come with the release. `install.dest`, `config.dest`, `bios.dir` and `perGame.path` are checked after resolving links, at the moment of writing. A size limit on every download and archive.

**Signed remote catalogue**: signature check and folder rules are ported (spec 07 §1.14), switched off as today; its routes answer "off".

Accepted: `nes` gives the same bytes in the 20 scenarios; `ppsspp` installs, plays and closes on both VMs. The other packs give the bytes of their recorded scenarios; none was started on a real PC yet.

## 13. Shell and interface

**Shell**: Electron 45, one copy, `electron/main.js` chooses by flag: the interface, `--gamecore-browser`, `--discord`, `--gamecore-tv=<name>`.

- **The address stays `http://127.0.0.1:<port>`** (both present `main.js`; spec 10 says `localhost`, wrong). Profile folder names and `persist:` partitions stay. Otherwise favourites and accounts are lost.
- `--ozone-platform=x11` is forced on L (Wayland is the default since 38; `ELECTRON_OZONE_PLATFORM_HINT` no longer exists). `display-capture` is added to the accepted permissions (45). Frameless windows have round corners on L since 43: set `roundedCorners: false`. The binary is no longer fetched by `npm install` since 42: the release job fetches it on purpose.
- It keeps windows, boot page, cover, HUD, permissions. Power, processes and display logic are backend routes. It never starts the backend.
- Behind a game its main page is hidden and throttled, not destroyed. Discord and the browser are closed when not in use.
- Secrets go by environment or file, never on a command line.
- Discord sound: one path on both, fed by `gamecore share-sound`. On L the present PipeWire code stays until the new one passes the tests of spec 09 §4.4. On W process loopback is documented from build 20348 only: below it the share works without sound.

**Interface**: from the W source plus the L bezels, then in this order with the tests green at each step: (1) `gameCount` in `/systems` and `GET /games?systems=all`; (2) `cover` and `overlay` as small pages without React; (3) settings, wizard and CRT standby loaded on demand; (4) `framer-motion` out of the host, loaded only for a theme that touches it; (5) the second set of settings pages removed, its SDK names kept; (6) long lists draw the visible rows; (7) pad loop slowed behind a game. No test of the system: sentences chosen by `platform`, sections by `capabilities`.

The look does not change in this project: that work comes last, apart.

## 14. Install, session, update

**Engine** (`setup/src/engine.rs`): questions, `--dry-run`, `@GC-PROGRESS@ <pct> <label>`, warnings that do not stop, exit codes of today.

The two traits, `Step` and `SystemSetup`, are in `setup/src/system.rs`. Every step is asked first whether it can work at all (`check`), then what it would change (`plan`, where `--dry-run` stops), then changes it (`apply`, which records the first value before). `undo` works from the record only.

What is not in the record is not undone. Player data is never deleted. The records of the Python editions (`/var/lib/gamecore/manifest.env`, `install-manifest.json`) are read, so that a PC they installed can be repaired or uninstalled.

**Modes**: console (default) and application, as today. **Entry**: L a short bash script (distribution, download, check, `sudo gamecore-setup install`); W `GameCore-Setup.exe`, which holds the release. Both can show the wizard: `gamecore-setup wizard` serves its pages on a loopback port with a one-time token, the shipped shell shows them without rights.

**Session**: L systemd units as today; W `gamecore-session run`, elevated, holds the mutex, starts the server elevated and the shell without rights.

**Update, same on both**

```text
download -> SHA-256 and signature -> room on disk -> unpack in <ROOT>/.update/new -> its own self-check
 -> no game running, or wait and say so -> guard on -> ending of sessions, stop
 -> each entry of ROOT to .update/prev, each new one to its place -> refresh -> start -> /api/ready, then the window, within 180 s -> guard off
 -> otherwise the entries before come back, and the TV says so
```

- The guard is a start-up unit (L) or a SYSTEM task (W) reading `plan.json`: a cut at any arrow ends on a whole version. `VERSION` travels inside the folder it names.
- ROOT itself is never renamed: DATA may be in it (old L installs). Only the entries that `release.json` lists are moved, one by one, with a journal, and every cut point is tested on that layout too.
- L: the server downloads without rights. The helper copies the archive to a folder of root, checks its **signature** there, and installs units, sudoers and itself only from that copy.
- The previous version must be able to read what the new one wrote; otherwise the update says that it cannot go back.

**Helper verbs** (closed; the ids come from `/usr/lib/gamecore/catalog`, root's copy): `install-packages <pack>`, `remove-packages <pack>`, `udev <pack>`, `remove-udev <pack>`, `host-access <pack>`, `remove-host-access <pack>`, `swap`, `swap-back`, `refresh`, `session <console, desktop, once>`, `suspend`, `poweroff`, `reboot`. Sudoers names whole command lines.

**Signing key**: made and kept by the owner. Until then a development key, which release builds refuse.

## 15. Crates

Newest stable versions on the crates.io index on 2026-12-24. They compile together on Linux. Compiler: Rust **1.100.1**, pinned by `rust-toolchain.toml` (`rusqlite`, `zbus` and `zip` ask for 1.89, `sevenz-rust2` for 1.93).

| Crate | Version | For |
|---|---|---|
| `tokio`, `tokio-util` | 1.55, 0.7.20 | runtime, cancellation |
| `axum` (`ws`, `multipart`), `tower-http` (`fs`, `catch-panic`) | 0.8.9, 0.7.1 | HTTP; the cache headers of spec 01 are our own layer, since `ServeDir` does not document an ETag |
| `serde`, `serde_json` (`preserve_order`) | 1.0.230, 1.0.157 | files and answers |
| `rusqlite` (`bundled`) | 0.44 | database. Compiles C |
| `ureq` | 3.6 | downloads. Default TLS (`aws-lc-rs`, own root certificates, which a fresh Windows lacks). Compiles C: `AWS_LC_SYS_PREBUILT_NASM=1` in `.cargo/config.toml` avoids NASM on W |
| `argon2`, `hmac`, `sha2`, `sha1`, `md-5`, `crc32fast` | 0.6, 0.13, 0.11, 0.11, 0.11, 1.5 | password (verified with the parameters found in the stored text), cookie, checksums |
| `getrandom`, `subtle` | 0.4, 2.6 | secrets, constant-time comparison |
| `ed25519-dalek` | 3.0 | releases, catalogue channel |
| `image` (png, jpeg, webp), `webp` | 0.25, 0.3 | decoding; encoding by libwebp through `encode_advanced`. Compiles C. The ICC block is written by our own code |
| `zip`, `sevenz-rust2`, `tar`, `flate2` | 9.10, 0.30, 0.4, 1.1 | archives |
| `quick-xml` | 0.43 | LaunchBox, streaming |
| `regex` | 1.13 | pack patterns, names |
| `unicode-normalization`, `unicode-properties` | 0.1, 0.1 | `normalize` |
| `jiff` | 1.1.1 or later | local dates. 1.1.0 can hang when a logger asks the time, as ours does |
| `percent-encoding`, `shlex` | 2.3, 2.0 | addresses, launch arguments (L) |
| `anyhow`, `log` | 1.0.105, 0.4.35 | errors, logs |
| **`platform` only:** `windows`, `windows-core`, `zbus`, `x11rb`, `rustix`, `libloading` | 0.101, 0.101, 6.8, 0.14, 1.1, 0.9 | the systems; no C |
| **Tests only:** `tempfile`, `tower`, `tokio-tungstenite`, `futures-util` | 3.27, 0.5, 0.29, 0.3 | temporary folders, routes asked without a port, a websocket client |

By hand, because it is shorter than a dependency: arguments, MIME table, cookie parsing, systemd beat, INI and CFG line editors, `SequenceMatcher`. A new crate must say in its pull request what it replaces. `cargo deny` runs in CI. Release build: `lto = "thin"`, `codegen-units = 1`, without debug information: a panic names its file and line all the same.

## 16. Working on it

```text
npm install
npm run dev
```

Needed once: Rust by `rustup`, Node 22 or later, a C compiler (`base-devel`, or the Visual Studio Build Tools). The command checks the three and prints what to install.

`scripts/dev.mjs` makes the sandbox (`.sandbox/`, invented games), starts the backend on a **fake PC** on port **18765**, starts Vite on 5173 with a proxy that sends the backend's own `Host` and `Origin`, and builds again when a `.rs` file changes. It opens no window by itself.

| Option | Effect |
|---|---|
| `--shell` | also Electron |
| `--as linux`, `--as windows` | the fake shows that system's capabilities |
| `--real` | the real PC with sandbox data; asks first |

Ports 8765 (an installed GameCore) and 8770 to 8799 (addons) are never used. The fake answers as a PC would, and `POST /api/dev/<event>` makes things happen (pad, sleep, disk, a game without a window). These routes and the fake exist only with the Cargo feature `fake`.

`npm run check` (`scripts/check.mjs`) is everything CI runs, including `cargo check -p platform` for the other system. `npm run package` makes the release of this system, and refuses a program that holds the address of those routes. On a PC with little memory free: `CARGO_BUILD_JOBS=2`.

## 17. Tests

| Level | What |
|---|---|
| Unit | decisions, at the end of the file, or `<file>/tests.rs` over 150 lines |
| Rules | every numbered rule of the specs' "rules that were bugs" tables is a test with `// spec 05 R12`; `check-tree` prints the numbers without a test, or with a reason in `contract/untested.d/`. The numbers and their sentences are in `contract/rules.json` |
| Bytes | `nes` scenarios, `.primary.json`, `systems.json`, INI and CFG editors, name rules, scores |
| Feature | the routes of a feature on a temporary folder and a fake PC |
| Contract | below |
| Pipeline | the server, `gamecore fake-game`, real files: launch, freeze, close, sleep, adoption |
| Power cut | the server is killed at each `crash_point("name")` (nothing in a release): store write, placement, install, swap; started again, nothing is lost |
| Platform | the real code where harmless: files, links, a small process tree |
| Interface, shell | the present vitest and node tests |
| VM, real PC | what no test can show: a list kept in `docs/TESTING.md` |

**No test shows a window, makes a sound or sends a notification on the desktop of the person who runs it.**

### Contract

1. `contract/make-sandbox.mjs` makes the data: invented games, two profiles, play time, old and broken files. Nothing personal.
2. `contract/record.mjs` (Node, no dependency) sends `requests.json` to a present server **in a VM**, once per system.
3. Each answer is one file `recordings/<system>/<nnn>-<name>.json`:

```json
{"request": {"method": "GET", "path": "/api/systems", "headers": {}, "body": null},
 "status": 200, "headers": {"content-type": "application/json"}, "body": {},
 "events": [], "files": {"config/theme.json": "<json, or its sha256 and size, or null when deleted>"}}
```

4. `backend/tests/contract/` replays them on a copy of the sandbox, on a fake PC of that system. Dates, ports, paths and random ids are replaced by marks first, by the rules of `contract/marks.mjs`. A key more is named in `contract/added.json`, with its reason; none may be missing or changed. `GAMECORE_CONTRACT_DIR` names another `contract/` folder, for recordings that are not merged yet.
5. `contract/differences.d/`, one file per package, lists every accepted difference with a sentence and the spec's number. An unlisted difference fails. A listed one that no longer happens fails, unless it says `until` which package. A request whose route answers "not ready yet" is counted, not failed. A route that answers and has no recording and no reason in `untested.d/` fails, as does a reason for a route that does not exist. `GAMECORE_CONTRACT=strict`, for the integration, also refuses routes that are not written, every `until`, and a system without recordings.

## 18. Budgets, files, names

Targets, replaced by the present figure wherever the Python edition is already better.

| Budget | Target | Checked |
|---|---|---|
| Server: start to `/api/ready`, 2000 games | 300 ms | CI, three times that |
| Server memory at rest | 40 MB | VM |
| Server processor time at rest or behind a game | 0.5 % of a core | VM |
| `/systems` warm; all games of 2000, warm | 5 ms; 20 ms | CI |
| Launch to process started, `nes`, pads set | 150 ms | pipeline test |
| Server killed to interface connected | 2 s, game untouched | pipeline test |
| First script; `cover` and `overlay` pages | 300 KB; 10 KB each | CI |
| Requests at the first home; rows for 2000 games | 6; 60 | vitest |

Most of the memory of GameCore is Chromium: the total falls mainly by lighter pages and closed windows. The report must say so.

| Rule | Value |
|---|---|
| File size | 400 lines wanted; over 600 split before adding; over 800 refused. Tests half as much again |
| Function | about 50 lines, three levels |
| Names | functions start with a verb; yes or no is `is_ has_ can_`; no `Manager`, `Impl`, `utils`, `helpers`, `common`, `misc` |
| Implementations | `LinuxAudio`, `WindowsAudio`, `FakeAudio` |
| Existing routes, events, files, variables, units | never renamed |
| Limits of time or size | a named constant with one line saying where the number comes from |
| Comments | English, the reason only, one to three lines |

`scripts/check-tree.mjs` enforces: sizes, forbidden names, `cfg` and `unsafe` border, `axum` only in `server/` and `routes.rs`, forbidden write functions, spec rules without a test.

## 19. To prove first

P1: yes, on Linux; `platform` is checked for Windows from Linux. The Windows side of `backend` has not been compiled there yet. P2: yes, by `backend/tests/present_formats.rs`. P4: `platform/examples/job_adoption.rs` is written and compiled, not run.

| # | Question | How | If not |
|---|---|---|---|
| P1 | Do the crates of section 15 compile together, and does `platform` check for the other system without its tools? | empty workspace | CI only for the other system |
| P2 | Does `argon2` 0.6 accept a hash, and `hmac` a cookie, made by the Python edition? | one test each | an older version |
| P3 | SDL2 as the reader on Manjaro: the five checks of spec 06 §5.4 | small program; a VM for 2, 3 and 5, a real pad for 1 and 4 | evdev, same types |
| P4 | Job Object with adoption after the server dies; rename over an open file | small program, W VM | the present Python method, copied call by call |
| P5 | Shell started by an elevated wizard | both VMs | questions in the terminal |
| P6 | Electron 45: Discord, cover above a game, transparent HUD | VM, then a real PC | 44, supported until 02/03/2027 |
| P7 | `sevenz-rust2` on RetroArch's archive | one file | pinned `7zr.exe` |
| P8 | `webp`: `exact`, method and ICC, sizes on real covers | 200 covers | `libwebp-sys` in `platform` |
| P9 | Sound without Discord on L | spec 09 §4.4 | present PipeWire code |
| P10 | Unsigned program against SmartScreen and Smart App Control | clean W VM | a certificate, which costs money |

A VM cannot prove Bluetooth pads, Modern Standby, HDMI sound or real frame rates. Until the real PC list is done they are said to be **not proven**.

## 20. Not built

Other packs. Plugins or scripts in packs. Traits with one implementation, a layer over SQLite, dependency injection. Generated TypeScript types. A new look. A replacement for Caddy. Telemetry. macOS, ARM, other distributions. The dead weight listed at the end of each spec.

## 21. Open questions

| Question | Taken until it is answered |
|---|---|
| Key that signs the releases | a development key, which a release build refuses |
| Data inside the program folder on old Linux installs | accepted; a move is offered, never made alone |
| Signed remote catalogue | off, as in the Python editions |
| Code signing certificate for Windows | none |
| SSH on Linux | a choice in the wizard, ticked in console mode as today |
