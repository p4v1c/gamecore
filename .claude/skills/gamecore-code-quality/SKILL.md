---
name: gamecore-code-quality
description: Code quality rules for GameCore. Small modules, one owner per fact, the borders between platform, backend, setup and interface. Use whenever writing, refactoring or reviewing code in this repository (Rust, React, Electron, packs, themes, scripts).
---

# GameCore code quality

Small modules with one job, one owner per fact, no layer leaks. Pair with `gamecore-naming`, `gamecore-file-size`, `gamecore-comments`. The reasons are in `docs/architecture/architecture.md`.

## Borders (hard)

| Place | Owns | Must not |
|---|---|---|
| `platform/src/interface/` | what a system must offer, in our words | decide anything |
| `platform/src/{linux,windows,fake}/` | how each does it, same file names | hold policy; let `HRESULT` or an exit code out |
| `backend/src/<feature>/routes.rs` | read the request, call, answer | decide |
| `backend/src/<feature>/mod.rs` | what others may call, `State`, `routes()` | hold logic |
| other files of a feature | one concern each | name `axum` (but `StatusCode`), a system, or another feature's inside |
| `backend/src/foundation/paths.rs` | every path of the player and of the program | (nobody else joins a path to a root) |
| `setup/src/{linux,windows}/` | the steps of an installation | |
| `catalog/<id>/` | everything about one emulator, as data | need a line of code of its own |
| `frontend/src/App.tsx` | input, websocket, error borders | be touched by themes |
| a screen's `index.tsx` | its decisions | hold markup a theme may change |
| `Default*View.tsx` | markup | hold behaviour |

## Rules

1. **One source of truth.** Before writing a list, a path, a limit, a regex: search. If it exists, use it.
2. **One file, one job.** Described with "and"? Split it.
3. **Functions** of about 50 lines and three levels at most, with early returns.
4. **Decisions are pure functions** from facts to a value. Files, programs and the system are at the edge.
5. **What may block goes through `app.workers.run(family, LIMIT, ...)`**: files, the database, every call to `Machine`. Never a lock held over an `await`.
6. **Player data is written by a `JsonStore` or `platform::files::write_atomically`.** Power cuts happen.
7. **Unreadable is not empty.** A file that cannot be read is never treated as absent, nor replaced before it was copied aside. The same for a question to the system: `Err`, `None` or `Look`, never `false`.
8. **What can be recovered degrades**: log, go on, tell the player if they can act. An `unwrap` stops the TV.
9. **Errors.** `Error::refused` and its sisters carry a sentence for the player. Everything else is `anyhow` with a context, logged once.
10. **No speculative abstraction.** A trait for the systems, since there are three; otherwise not before the second real use.
11. **`unsafe`** only in `platform`, one call per block, with a `SAFETY:` line.
12. **Processes.** A game is a tree (a process group, a Job Object), never one id. An id is checked with its start time before it is killed.
13. **Interface.** Pad input through the bus (`onGp('gp:confirm', fn)`). One Zustand store. Typed wrappers of `api/`, no raw `fetch`, no `any`. No test of the system: sentences by `platform`, sections by `capabilities`.
14. **Dead code goes**, once nothing calls it: scripts, workflows, units and documents too.

`npm run check` is the floor, not the goal.
