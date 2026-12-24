---
name: gamecore-docs
description: Keep the documents of GameCore in step with its code. Use whenever a route, an event, a file of the player, a field of a pack, a part of the theme SDK, a command or a behaviour is added, renamed or removed, and before opening a pull request.
---

# GameCore documents

A change of code and its document are one commit. An old map is worse than none.

| You changed | Update |
|---|---|
| a feature of the backend: route, event, file of the player, rule | `docs/architecture/<feature>.md` |
| a border, a shared type, a decision, a crate | `docs/architecture/architecture.md`, and a line under "What the code corrected" in its `README.md` |
| how one adds or runs something | `CONTRIBUTING.md` |
| an answer that differs from the Python editions | `contract/differences.d/<package>.json` |
| a rule that has no test | `contract/untested.d/<package>.json`, with the reason |
| the theme SDK, a theme's contract | `docs/themes/` |
| what a player sees | `README.md`, `CHANGELOG.md` |

## How to write

- English, direct, tables and lists before paragraphs.
- First what the reader needs to act, then the reason in one or two sentences.
- Name files as `inline code`. Never their number of lines: it rots.
- One fact in one place: link the document that owns it.
- Every "do not" names the failure that taught it.
- Then read the diff: is each new public name in a document?
