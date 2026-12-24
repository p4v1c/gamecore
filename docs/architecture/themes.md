# Themes

`backend/src/themes/`. A theme is a folder of `<DATA>/config/themes/` with a `theme.json`. The interface loads and runs it; the server only reads that file, checks it, and remembers which one is on. How to write one: `docs/themes/`.

| Route | Does |
|---|---|
| `GET /api/themes` | every theme that can be read, the one that is on, the SDK number |
| `POST /api/themes/active` | puts one on, `null` for the built-in look; sends `theme:changed`. The active profile wears it from now on |

| File | Holds |
|---|---|
| `manifest.rs` | `theme.json`, checked |
| `choice.rs` | `config/theme.json`: `{"active": id or null}` |

For the other features: `active`, `shipped`, `check`, `choose`.

## What is surprising

- **"Nobody chose" and "the built-in look was chosen" are two answers.** Holding L1+R1 writes `null` to leave a theme that does not work; taking that for "nobody chose" would put the theme back.
- What a theme needs and gets wrong leaves it out of the list. What is optional and wrong is left out alone. A line of the log says it in both cases.
- Every file a theme names (`entry`, `preview`, `styles`, the sounds) must be in its folder once links are followed. `\` and `:` are refused on both systems.
- A theme without both surfaces, or for a newer SDK, is listed and cannot be put on: the page shows why.
- `SDK_VERSION` is also in `frontend/src/lib/themeSdk.ts`. A test compares them.
