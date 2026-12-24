---
name: gamecore-catalog-pack
description: Add or change an emulator, system or application pack in GameCore's catalog/<id>/ (pack.json, seed, art, tests). Use whenever a console, an emulator, an application or a field of a pack is involved.
---

# GameCore catalogue pack

An emulator or an application is **one folder of data**. Nothing in it is run, on either system.

```text
catalog/<id>/
  pack.json         what backend/src/packs/pack.rs accepts, and nothing else
  logo.png          the tile
  art/              pictures for the themes, with SOURCE.md
  seed/             first settings of the emulator (seed/linux, seed/windows where they differ)
  tests/fixtures/   what the emulator must find in its files
```

## Steps

1. Copy the closest pack with the same `install.provider`.
2. `id` is the folder's name: lowercase, no separator.
3. What is the same everywhere goes at the top. What differs goes in `linux: {}` and `windows: {}`. A pack without a block for a system does not exist there.
4. `perGame` is required on an emulator.
5. Pads: name an existing `controllers.behaviour`. A new one is a function of `backend/src/packs/pads/`, from text to text, with fixtures of both systems.
6. `cargo run -p backend -- check-packs` reads every pack as an installed GameCore would.

## Red flags

- A line of code with the name of one emulator: a field of the pack is missing. Say so instead.
- A drive letter, `Program Files`, a home folder: use the tokens (`@EMULATORS@`, `@GAMECORE_DATA@`, `@HOME@`).
- An emulator that writes in the account's own folder on Windows: find its portable marker.
- `postInstall`, `packages`, `services`, `hostAccess`, `files`, `secrets`, `udevRule` in a pack that does not come with the release: refused.
- Exclusive full screen: nothing can be drawn over it. Set a borderless window in the seed.
