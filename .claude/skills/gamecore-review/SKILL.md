---
name: gamecore-review
description: Review a GameCore diff, branch or the whole repository against the rules of the project, and give a short list of findings. Use when asked to review, to audit, to check a pull request, or before merging.
---

# GameCore review

One line per finding, with a place and a correction. No praise, no summary of the diff.

## 1. The machine first

```text
npm run check
node scripts/check-tree.mjs --rules
git diff main...HEAD
```

## 2. Then by eye

| Skill | Ask |
|---|---|
| `gamecore-code-quality` | right border? one owner per fact? a limit on what may block? unreadable treated as empty? |
| `gamecore-tests` | does each correction have a test that failed before? the failures too? |
| `gamecore-file-size`, `gamecore-naming`, `gamecore-comments` | budgets, names that lie, comments that repeat the code |
| `gamecore-docs` | each new public name in its document? differences and untested rules given with a true reason? |
| `gamecore-human-touch`, `gamecore-legibility`, `gamecore-visual-review` | when something is seen: pictures of each theme, two passes |
| `gamecore-commit-pr` | messages, nothing personal in the diff |

Look twice at: a write to a file of the player, a process that is ended, a path made from a request, a program run as root, a lock and an `await`, a wait without a limit.

## 3. Report

```text
Verdict: ship | correct first | redo
Blocking:   file:line, the fault, the correction
Should fix: ...
Numbers:    files over budget, rules without a test, tests run and their result
```
