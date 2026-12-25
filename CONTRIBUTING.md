# Contributing

GameCore is a console: whatever you add must work with a controller only, on both systems, on a fresh install, and after a power cut.

## Once

[Rust](https://rustup.rs), [Node 22 or later](https://nodejs.org) and a C compiler: `base-devel` on Manjaro, the Visual Studio Build Tools on Windows. The first command of cargo fetches the pinned compiler by itself. The first `npm run dev` compiles for some minutes; after that a change takes seconds.

## Every day

| Command | Does |
|---|---|
| `npm install` | once, and when the interface's libraries change |
| `npm run dev` | an invented PC on port 18765 and the interface on <http://127.0.0.1:5173>. Both are renewed when a file changes. The data is in `.sandbox/`: delete it to start afresh. |
| `npm run dev -- --as windows` | the same, as a Windows PC would answer |
| `npm run dev -- --real` | your real PC. Asks first: your sound, network, screen and power will obey |
| `npm run check` | everything a pull request must pass |
| `npm run package` | the release of this system: [release.md](docs/architecture/release.md) |
| `cargo test -p backend --features fake audio` | the tests whose name holds `audio` |

On a PC with little memory free: `CARGO_BUILD_JOBS=2`.

Make something happen on the invented PC: `curl http://127.0.0.1:18765/api/dev` lists what it can do, each with the body it takes. To see a page when the PC refuses:

```text
curl -X POST http://127.0.0.1:18765/api/dev/refuse -d '{"concern": "audio", "refuses": true}'
```

## Where is...?

| To change | Open |
|---|---|
| a route or a decision | `backend/src/<feature>/` |
| how Linux or Windows does it | `platform/src/<system>/<concern>.rs` |
| what the invented PC answers | `platform/src/fake/<concern>.rs` |
| a path of the player's folder | `backend/src/foundation/paths.rs`, the only module that joins a path to a root |
| an event of `/ws` | `backend/src/foundation/events.rs` |
| an emulator | `catalog/<id>/`: `pack.json`, and `pads.rs`, `hooks.rs` when it needs code: [packs.md](docs/architecture/packs.md#add-an-emulator) |
| a screen; the look; a window or the HUD | `frontend/src/`; `themes/<name>/`; `electron/` |
| an install step | `setup/src/<system>/<step>.rs` |

Inside a feature: `mod.rs` says what it does and which functions others may call; `routes.rs` reads the request, calls, answers; every other file has one concern.

## Adding something: the sound page as an example

The sound page is small and has every part a feature can have. Open its files while you read.

**1. What the system must offer:** `platform/src/interface/audio.rs`. A trait, and types in our words. "Could not tell" is an `Err`, never `false` or an empty list. There is no decision here: that the volume of an unreadable PC is shown as 100 is not written in this file.

**2. Three answers to it.** `platform/src/linux/audio.rs`, `platform/src/windows/audio.rs`, `platform/src/fake/audio.rs`: always the same file name. A program is asked by `command::ask`, which gives it a time limit. The text it prints is read by a function of its own, tested with real output. The fake answers as a PC would, notes what it was told, and can be made to refuse. Check the system you are not on:

```text
cargo clippy -p platform --all-targets --features fake --target x86_64-pc-windows-msvc -- -D warnings
```

A **new** concern, `uptime` for example, is also named in:

| File | What |
|---|---|
| `platform/src/interface/mod.rs` | `mod uptime;` and `pub use uptime::*;` |
| `platform/src/lib.rs` | a field of `Machine` |
| `mod.rs` of `linux/`, `windows/` and `fake/` | `mod uptime;` and a line in `machine()` |
| `docs/architecture/architecture.md`, section 6 | a row of the table |

**3. The decision:** `backend/src/settings/audio.rs`. It knows no system and no HTTP. Whatever may block goes through a worker with a limit, because a sound server that hangs must not stop the TV:

```rust
app.workers.run("audio", LIMIT, move || audio.set_volume(percent)).await?;
```

The first word is the family: what hangs together. Three calls of a family run at once, the next ones wait.

A refusal the player can act on is `Error::refused(...)` with a sentence; anything else is logged and becomes a plain one.

**4. An event, if other screens must know:** a variant of `Event` in `backend/src/foundation/events.rs`, sent by `app.events.send(...)`. Here `audio:changed`.

**5. The routes:** `backend/src/settings/audio/routes.rs`.

```rust
.route("/api/settings/audio/volume", post(post_volume))
```

A body is a struct read with `JsonBody<T>`, the parts of the address with `Path<T>` and what follows `?` with `Query<T>`, all three from `crate::server`: a wrong one is refused with a sentence. Axum's own would answer in plain text, and a check refuses them. The feature's `routes()` is already in the table of `backend/src/server/routes.rs`; a new *page* of settings is added in `backend/src/settings/mod.rs`, a new *feature* in `app.rs` and in that table.

**6. The tests:** `backend/src/settings/audio/tests.rs`. A whole server on a temporary folder and a fake PC, without a port:

```rust
let server = TestServer::start();
let answer = server.post("/api/settings/audio/volume", json!({"volume": 130})).await;
assert_eq!(answer.json(), json!({"ok": true, "volume": 100}));
assert_eq!(server.pc().calls(), ["audio: volume 100"]);
```

Test what happens when the PC does not answer too: `server.pc().refuse("audio", true)`.

**7. The contract.** If the route exists in the Python editions, their answer is recorded in `contract/recordings/`, and `cargo test -p backend --features fake --test contract` compares. A difference you want goes in `contract/differences.d/<feature>.json` with its reason. A key, an event or a file **more** than they had goes in `contract/added.json`: `"GET /settings/audio": {"body.example": "why it is there"}`. What cannot be recorded goes in `contract/untested.d/<feature>.json`. A route that answers with neither a recording nor a line there fails `npm run check`.

**8. The document:** `docs/architecture/<feature>.md`, made with the feature: what it does, its routes, its files on the player's disk, what is surprising. The working rules in full are in `.claude/skills/`, one short file per subject.

**9. Look at it** with `npm run dev`, then `npm run check`.

### Only a route

Steps 3, 5, 6 and 8: a function in a file of the feature (not in its `mod.rs`, which only names things), a line and a handler in its `routes.rs`, a test, a line in its document. A route the Python editions do not have gets its line in `contract/untested.d/<feature>.json`, **without `/api`**:

```json
{"routes": {"GET /settings/audio/example": "new in this edition; the feature test covers it"}}
```

## Rules a check enforces

- No code for one system in `backend/`; no `unsafe` outside `platform/` and `setup/src/windows/win32/`.
- Files of the player are written by a store (`foundation/json_store.rs`) or by `platform::files::write_atomically`: a power cut then leaves the old file or the new one.
- No `unwrap`, `expect` or slice index outside tests: a file nobody expected must not stop the TV.
- A file above 800 lines is refused, a test above 1200. From 600 and 900 on there is a warning: split it before adding.
- A route that answers has a recording or a reason, and `contract/untested.d/` names no route that does not exist.

## Rules nobody can check

- A rule that was a bug once has a test that names it: `// spec 05 R12`. `node scripts/check-tree.mjs --rules` lists those still without one. They are counted, not refused.
- **Never copy a value a player could lose over a file that could not be read.** Unreadable is not empty.
- Every wait has a limit, a named constant with one line saying where the number comes from.
- Comments say why, in one to three lines of English. Names say what.
- No test shows a window, makes a sound, sends a notification or uses port 8765.
- Say what you compiled but did not run, and what only a real PC with a real pad can show.

## Pull requests

`feat(library): sort games by last played` for the subject, under 73 characters; the body says why. One change, its tests and its document (step 8) in one commit. `npm run check` is green.
