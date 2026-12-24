# Testing

`npm run check` is everything a pull request must pass. How to write a test, and where: [CONTRIBUTING.md](../CONTRIBUTING.md). The levels and what each is for: [architecture.md, section 17](architecture/architecture.md).

**No test shows a window, makes a sound, sends a notification, asks the internet, or uses the port of an installed GameCore (8765, and 8770 to 8799 of its addons).**

## One part at a time

| Part | Command |
|---|---|
| a feature of the server | `cargo test -p backend --features fake <words of the name>` |
| the real files, links and processes | `cargo test -p platform --features fake` |
| the same answers as the Python editions | `cargo test -p backend --features fake --test contract` |
| a whole game: start, freeze, close, server killed | `cargo test -p backend --features fake --test pipeline` |
| cuts of the power, while a file is written | `cargo test -p backend --features fake --test power_cut` |
| installer and update, with their own cuts | `cargo test -p setup --features fake` |
| a release refuses the development key | `cargo test -p setup --lib signature::`, without a feature |
| the interface | `npm run test:run` in `frontend/` |
| the shell, Electron replaced | `npm test` in `electron/` |
| rules of the tree, release, workflows | `node --test scripts/*.test.mjs` |

- `fake` gives the invented PC. A test that needs it and is run without it is not run at all: look at the count.
- A test that waits for a time fails on a busy PC. Before you call one unstable, run it alone, ten times. A longer limit is not a repair.
- A new test must have failed once: break the line it is for, and look.
- A test of text, such as those of the workflows, proves that something is written, not that it works.

## What GitHub runs

| Workflow | When | What |
|---|---|---|
| `ci.yml` | pull request, push to `main` | `npm run check` on Ubuntu and Windows, `shellcheck`, the development key, the crates; for a pull request the package too |
| `release.yml` | push to `main` that changes what is shipped | the same, then the release ([release.md](architecture/release.md)) |
| `verify-catalog.yml` | Mondays | whether the emulators, and what GameCore itself downloads, are still there and still archives or programs. It opens an issue and stops nothing |

The code of the system one is not on is only compiled by `npm run check`, and only that of `platform`. The other system is really tested there.

## A trial version

```text
npm run package -- --version v2.0.1 --development
```

Installs only over a build made the same way: the others refuse its signature. Never give it away: whoever has the source can sign for it.

In a virtual machine, never on the PC one plays on. Take a snapshot first, and go back to it.

| # | Trial | Accepted when |
|---|---|---|
| 1 | Install without a question, console mode | after a restart, the home is on the screen without a hand |
| 2 | The wizard, with a pad only | the same |
| 3 | `nes` and `ppsspp`: install, start a free test program, suspend, resume, save, close | the save is there, and still after a game of another profile |
| 4 | Server killed while a game runs | the game goes on, "Playing" is back within 2 s |
| 5 | Settings: sound, screen, Bluetooth, Wi-Fi | what the machine lacks is said |
| 6 | Two pads, one unplugged, back | the same players |
| 7 | Update; an update that does not start; the machine switched off before, during and after the change | a whole version each time, saves kept |
| 8 | Console to application and back; a trip to the desktop | the system is as recorded |
| 9 | Over an installed Python edition | games, play time, profiles, theme and password kept |
| 10 | Linux: the games inside the program folder | trial 7 passes there too |
| 11 | An addon installed, updated, removed | Python is fetched only then |
| 12 | Uninstall | the system as before; games, saves and settings kept |
| 13 | Windows never used: the installer as downloaded | what Windows says is written down |

## Only a real PC with a real TV

A virtual machine proves none of these. Until somebody has done them they are **not proven**, and a release note must say so.

- Bluetooth pads: pairing, battery, two at once, waking the PC
- Sleep and wake, with a game open; Modern Standby on Windows
- Sound over HDMI, after the TV was off, and on another output
- 4K, 120 Hz, HDR, a change of display mode that is not confirmed
- A game shared on Discord, with its sound
- Bezels around a game
- Every screen read from the sofa
