---
name: gamecore-tests
description: Testing rules for GameCore. Rust unit, feature, contract, pipeline and power-cut tests, vitest for the interface, node tests for the shell and the scripts. Use whenever adding logic, correcting a bug, refactoring, or before a pull request.
---

# GameCore tests

| What | Where | Run |
|---|---|---|
| a decision | at the end of its file; `<file>/tests.rs` over 150 lines | `cargo test -p backend --features fake <word>` |
| the routes of a feature | `backend/src/<feature>/tests.rs`, with `TestServer` | the same |
| same answers as the Python editions | `contract/recordings/` | `cargo test -p backend --features fake --test contract` |
| the real program on a fake PC | `backend/tests/pipeline.rs` | `--test pipeline` |
| a power cut at a named point | `platform::crash::crash_point("...")` and `backend/tests/power_cut.rs` | `--test power_cut` |
| the text a program prints | beside its parser in `platform/src/<system>/` | `cargo test -p platform --features fake` |
| the interface and the themes | `<file>.test.ts(x)`, `frontend/src/themes/` | `npm run test:run` in `frontend/` |
| the scripts | `scripts/*.test.mjs` | `node --test scripts/*.test.mjs` |

Everything: `npm run check`.

## Rules

1. **Nothing reaches the desktop of the person who runs it**: no window, sound, notification, power, network or port 8765. The feature `fake` is what guarantees it; a test that starts the program requires it.
2. **A correction starts with a test that fails.** A rule of the specs is named: `// spec 05 R12`.
3. Files are in `tempfile::tempdir()`, never in the home or the data folder.
4. Test what happens when the PC does not answer: `server.pc().refuse("audio", true)`. On `npm run dev`: `POST /api/dev/refuse`.
5. The name is a sentence: `a_volume_stays_between_0_and_100`.
6. No sleep to wait for something: wait for the condition, with a limit. Time is an argument of a decision.
7. No network. A download is tested against a server of the test, on port 0.
8. A refactoring first records what the old code gives.
9. What cannot be tested has a line in `contract/untested.d/`, with a true reason and who will look.
