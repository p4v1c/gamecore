---
name: gamecore-file-size
description: Prevent giant files in GameCore. Use before adding code to a file, when creating a module, when a file passes 400 lines, and in every review. Gives the budgets and how to split Rust modules, React screens, the shell and theme styles.
---

# GameCore file size

| Lines | | Do |
|---|---|---|
| up to 400 | wanted | |
| 401 to 600 | | a new concern goes in a new file |
| 601 to 800 | too long | split **before** adding |
| over 800 | refused by `scripts/check-tree.mjs` | |

Tests: half as much again. Functions: about 50 lines. One React component per file.

Exempt: data (`gamecontrollerdb.txt`, seeds, fixtures, recordings), lock files, `LICENSE`, `CHANGELOG.md`.

## How to split

- **Rust module**: `x.rs` keeps the main type and its functions, `x/<concern>.rs` takes a concern, `x/tests.rs` the tests once they pass 150 lines. `packs/pack.rs` is an example.
- **Feature**: one file per concern beside `mod.rs`: `late_saves.rs`, `suspend.rs`.
- **Platform**: the same concern keeps the same file name for every system; what is long goes in `linux/<concern>/`.
- **React screen**: decisions in `index.tsx`, markup in `Default*View.tsx`, pure functions in `lib/`, state in a `use*` hook.
- **Shell**: one module per window or subject of messages.
- **Theme**: `css/<concern>.css`, imported in order by `theme.css`.

Never by line number ("part 1"), never into a drawer (`utils`, `helpers`, `common`).
