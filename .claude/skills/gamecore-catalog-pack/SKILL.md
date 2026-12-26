---
name: gamecore-catalog-pack
description: Add or change an emulator, system or application pack in GameCore's catalog/<id>/ (pack.json, pads.rs, hooks.rs, seed, art, tests). Use whenever a console, an emulator, an application or a field of a pack is involved.
---

# GameCore catalogue pack

An emulator or an application is **one folder**: data, and Rust code beside it when it needs some, compiled in the server ([docs/architecture/packs.md](../../../docs/architecture/packs.md)). Nothing in the main code names a pack.

```text
catalog/<id>/
  pack.json         what backend/src/packs/pack.rs accepts, and nothing else
  logo.png          the tile
  art/              pictures for the themes, with SOURCE.md
  seed/             first settings of the emulator (seed/linux, seed/windows where they differ)
  tests/fixtures/   what the emulator must find in its files
  pads.rs           how its pads are written, when it does not find them itself
  hooks.rs          what it does around a launch, in the background, after its install
```

## Steps

1. Copy the closest pack with the same `install.provider`.
2. `id` is the folder's name: lowercase, no separator.
3. What is the same everywhere goes at the top. What differs goes in `linux: {}` and `windows: {}`. A pack without a block for a system does not exist there.
4. `perGame` is required on an emulator.
5. Pads: `controllers.strategy` is `none`, `retroarch` or `own`, which is `pads.rs`: from text to text, with fixtures of both systems. Several emulators written alike share code in `backend/src/packs/`.
6. `cargo run -p backend -- check-packs` reads every pack as an installed GameCore would.

## Red flags

- A line of the main code with the name of one emulator: it belongs in the folder of the pack.
- A drive letter, `Program Files`, a home folder: use the tokens (`@EMULATORS@`, `@GAMECORE_DATA@`, `@HOME@`).
- An emulator that writes in the account's own folder on Windows: find its portable marker.
- `packages`, `hostAccess`, `sandbox`, `udevRule` in a pack that does not come with the release: taken out.
- An emulator or a BIOS that a port has to wait for: a script in the ROM folder starts without them.
- Exclusive full screen: nothing can be drawn over it. Set a borderless window in the seed.
