---
name: gamecore-naming
description: Names in GameCore: files, modules, functions, types, constants, React components and hooks, tests, routes, events, packs, variables, branches. Use whenever creating or renaming anything, or reviewing names.
---

# GameCore names

English, whole words, but for the usual ones (`id`, `db`, `gp`, `emu`). Follow what the folder already does.

**Never rename** a route, an event, a file of the player, a key in it, a `GAMECORE_*` variable, a unit, a task or a command: installed PCs, addons and themes call them.

| Kind | Pattern | Example |
|---|---|---|
| Rust file | `snake_case.rs`, a concern | `late_saves.rs` |
| Platform file | the same name in `interface linux windows fake` | `audio.rs` |
| Implementation | system, then trait | `LinuxAudio`, `WindowsAudio`, `FakeAudio` |
| Function | starts with a verb; a reader may be a noun | `choose_output`, `level` |
| Yes or no | `is_ has_ can_` | `is_default` |
| Limit | constant with its reason in one line | `const STOP: Duration` |
| Test | a sentence that says the behaviour | `an_old_flat_pack_is_the_one_of_its_system` |
| Route | `/api/<noun>/...`, `{system_id}` | `/api/systems/{system_id}/games` |
| Event | `<domain>:<past or noun>` | `audio:changed` |
| Pack id | lowercase, no separator, the folder's name | `ppsspp` |
| Script | `kebab-case.mjs` | `check-tree.mjs` |
| React component, hook, library | `PascalCase.tsx`, `useCamelCase.ts`, `camelCase.ts` | `SessionBar.tsx` |
| Document | `<feature>.md` | `media.md` |

## Smells

- `data`, `info`, `tmp`, `handle`, `new_*`; `Manager`, `Impl`, `utils`, `helpers`, `common`, `misc` (refused by a check).
- A name that lies: `get_*` that writes, `is_*` that gives something else than yes or no.
- The name of one theme or emulator in shared code.
- Two names for one thing. A `SystemId` (a tile) and a `PackId` (a program) are two things.
