---
name: gamecore-commit-pr
description: Commit, branch and pull-request rules for GameCore, and the dangers of a release. Use whenever committing, pushing, opening or merging in this repository.
---

# GameCore commits and pull requests

## Dangers, first

- **A release is installed by the PCs of players.** Never push to `main` directly, never start the release workflow from a branch, never without the word of the owner for that version.
- The repositories of the two Python editions are not touched from here.
- No secret, key, address, account name or home path in a file or a message.

## Branch and message

`feat/<topic>`, `fix/<topic>`, `refactor/<topic>`, `docs/<topic>`.

```text
<type>(<area>): <what changes, present tense>

<why: what broke and how, what a reader would otherwise have to find again>
```

- Types: `feat fix refactor docs test build ci chore revert`. The area is the feature: `launch`, `packs`, `platform`, `orbit`.
- English, subject under 73 characters, no final period.
- One change, its tests and its document in one commit.

## Pull request

The title is the subject of the main commit. The body: **What**, **Why**, **Checked** (commands and their results; what was only compiled; what a real PC still has to show), **Not done**.

`npm run check` is green before it is opened.
