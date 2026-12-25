# Release

One command makes what players install, the same on a PC as on the server that publishes:

```text
npm run package                          target/package/out/, for the system it runs on
npm run package -- --version v2.0.0      with that version; that of the file VERSION otherwise
npm run package -- --development         a trial: its programs accept the key of the source, and it is signed with it
```

| File | What it does |
|---|---|
| `scripts/package.mjs` | builds, gathers, checks, tries, archives, makes the installer |
| `scripts/package/contents.mjs` | which file of the repository goes where, and what must be there |
| `scripts/package/sdl.mjs` | the SDL2 and SDL3 of a Windows release: where they come from, and their sums |
| `scripts/package/exe-identity.mjs` | gives Electron's Windows program our name and icon |
| `scripts/package/installer-head.sh` | the start of the Linux installer |
| `scripts/sign-release.mjs` | `.sha256`, `.sig`, and the owner's key |
| `scripts/next-version.mjs` | the next tag |
| `scripts/verify-catalog.mjs` | whether what the packs install, and each address with a version in our own code, is still upstream |
| `.github/workflows/` | `ci.yml` the checks, `release.yml` the publication, `verify-catalog.yml` once a week |

## What is published

| System | Archive | Installer |
|---|---|---|
| Linux | `gamecore-ota.tar.gz` | `gamecore-installer` |
| Windows | `gamecore-ota.zip` | `GameCore-Setup.exe` |

Each with its `.sha256` and `.sig`: twelve files. **These names never change**: installed PCs ask for them. What the archive holds, and who checks it, is in [update.md](update.md#what-a-release-holds).

An installer is a small program with the archive behind it. It needs no network to begin, and cannot bring another version than its own. On Windows the program is `bin/gamecore-setup.exe`; on Linux a script, which asks for the rights (`sudo` in a terminal, `pkexec` from the desktop), unpacks in `/var/tmp` and leaves nothing there. Arguments go to `gamecore-setup`:

```text
bash gamecore-installer                       the questions, on the screen
bash gamecore-installer install --dry-run     what it would change
```

`gamecore-full.tar.gz` of the Python edition is gone: it was the same with the pictures, which are in the packs now.

## What stops it

| Refused | Why |
|---|---|
| a file the updater asks for is missing | every PC would refuse the release |
| Windows: SDL cannot be downloaded, or is another file than the one we looked at | no pad would do anything |
| a program holds a word of the trials (`TRIAL_WORDS`) | built with `fake` or `development-key`, it accepts what anybody signed |
| Linux: a program names the home folder of whoever built it | it would tell a name to everybody |
| a program does not start | the same trial as an update makes on the player's PC; Electron runs as Node, without a window |

Only files git knows are taken: what lies about in a working copy stays there.

`/api/dev` is kept out by the search for `TRIAL_WORDS`: no step starts the server of a release to ask it. Nor does any step open the window of an installer. The Windows edition in Python does that on GitHub; here it is a trial by hand ([TESTING.md](../TESTING.md)) until the wizard is in both installers.

## A version

A push to `main` that touches something shipped is a release, and every installed PC offers it. **To merge is to publish.** The paths are in `release.yml`; a test fails when a shipped file is in none of them.

```text
push to main -> ci.yml on both systems -> next version -> both packages -> signature -> published
```

- A red step anywhere stops it before the tag exists: the tag is made with the release, on the commit that was built.
- The first version is `v2.0.0`, above both Python editions: a PC that comes from one compares the numbers.
- Major to 99, minor to 9, patch to 99, each carried into the one above. After `v2.9.99` comes `v3.0.0`.
- **A theme that changed needs a newer `version` in its `theme.json`.** Installed PCs replace a theme only by a newer one: the change would be published and never seen. A test compares with the last tag.
- A release that writes something in the player's folder that the version before cannot read sets `OLDEST_READER` in `package.mjs`. The way back is then refused, instead of losing it.

## The key

The builds run hundreds of libraries of others, so they never see the key. The job `publish` alone does, with no library but Node's. It signs only files whose checksum is the one written where they were built, and only with a key that `RELEASE_KEYS` holds.

Once, by the owner:

1. `node scripts/sign-release.mjs --new-key <a file outside the repository>`. Keep a copy of that file offline: without it no installed PC can ever be updated again.
2. Put the line it prints in `RELEASE_KEYS`, in `setup/src/signature.rs`.
3. On GitHub, *Settings > Environments*: make `release`, allow it for the branch `main` only, and give it the secret `GAMECORE_RELEASE_KEY`, the text of the file.

Without the secret the last job is red and nothing is published. To replace a key, first release a version that holds both.

## On Windows

- The C++ library is linked into the programs (`+crt-static`): a new Windows lacks it, and the installer is the first to run.
- `exe-identity.mjs` writes over Electron's own resources, in their place. Its four pictures are smaller than the largest of our icon, so 64 pixels is the most there is.
- The archive is made by `System32\tar.exe`. The `tar` of Git, first in the path of a build server, writes no zip.
- Nothing is signed for Windows itself: there is no certificate. SmartScreen warns about `GameCore-Setup.exe`.
