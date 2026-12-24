---
name: gamecore-new-feature
description: How to add anything to GameCore, from deciding where the code goes to shipping it. Use at the start of every feature, route, settings page, emulator, theme surface or install step. Leads to the other gamecore-* skills.
---

# GameCore new feature

`CONTRIBUTING.md` walks through a whole example, the sound page. This is the order.

1. **Where?** The table "Where is...?" of `CONTRIBUTING.md`. An emulator is a pack (`gamecore-catalog-pack`), not code. Search first: the function you need may exist.
2. **The smallest slice that works**: the system's part (interface, three implementations), the decision with its test, the route, the event, the typed wrapper in `frontend/src/api/`, the screen.
3. **With a pad**: every screen can be reached and left, focus is never lost, nothing needs a pointer. Readable at 3 m (`gamecore-legibility`).
4. **When it fails**: what does the player see if the program is absent, the disk unplugged, the network down, the power cut in the middle? Write that test.
5. `gamecore-tests`, `gamecore-docs`, and for what is seen `gamecore-visual-review`.
6. `npm run check`, then `gamecore-commit-pr`.

## Done when

- [ ] right folder, no file over its size, no name of a system in the backend
- [ ] a test for each rule and each failure; the bug that came back has its number (`// spec 05 R12`)
- [ ] the other system is checked: `cargo clippy -p platform --target ...`
- [ ] the document is in the same commit
- [ ] works with a pad only, on a fresh install, and after an update
- [ ] said plainly: what was run, what was only compiled, what needs a real PC
