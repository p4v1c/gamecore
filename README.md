# GameCore

**Turn a PC under the TV into a game console.** Pick up a controller, press a button, play.

GameCore starts with the PC and takes the whole screen. Your games, emulators and apps are in one library, and everything, from Wi-Fi to updates, is done from the sofa. One program for Manjaro and Windows.

![The home screen in the Orbit theme: a NES picked among the consoles](docs/img/orbit.webp)

[![CI](https://github.com/p4v1c/gamecore/actions/workflows/ci.yml/badge.svg)](https://github.com/p4v1c/gamecore/actions/workflows/ci.yml)
[![Licence: GPL-3.0](https://img.shields.io/badge/licence-GPL--3.0-blue)](LICENSE)

[Features](#features) · [Themes](#themes) · [Install](#install) · [Controls](#controls) · [Addons](#addons) · [Development](#development)

## Features

- **Suspend and resume.** Leave a game in one gesture, do something else, and come back where you were.
- **Emulators ready to play.** GameCore installs them and sets up your controllers in each.
- **Profiles.** Saves, play time, favourites and theme for each player.
- **A library that looks like one.** Covers, screenshots, videos and descriptions, found for you.
- **Discord over your game.** Answer a call with the controller, and share your screen with the sound of the game.
- **A volume for each application.** Turn the game down without touching the call.
- **Web browser.** Driven by the controller, with a keyboard on the screen.
- **Rest mode.** Put the PC to sleep and wake it from the controller.
- **Your phone as a companion.** Send games, BIOS files and saves over the home network, behind one password.
- **Safe updates.** Signed, installed from the TV, and undone by themselves when the new version does not start.

## Themes

Five looks, changed in Settings and kept by each profile: the built-in one, and these four.

| Orbit | Shelf |
|---|---|
| ![Orbit](docs/img/orbit.webp) | ![Shelf](docs/img/shelf.webp) |
| **Jelly** | **Summer** |
| ![Jelly](docs/img/jelly.webp) | ![Summer](docs/img/summer.webp) |

A theme is a folder: [write your own](docs/themes/README.md).

## Install

> **The first release is in preparation.** Installers will be on the [Releases](https://github.com/p4v1c/gamecore/releases) page. It starts with two consoles, NES and PSP; the others follow. Until then, GameCore is tested in virtual machines, not yet with every controller and TV. To use GameCore today, take the edition for [Linux](https://github.com/p4v1c/GamecoreRenew) or for [Windows](https://github.com/p4v1c/GamecoreWindows).

| System | Installer | |
|---|---|---|
| Manjaro, Arch Linux | `gamecore-installer` | `bash gamecore-installer` |
| Windows 10, Windows 11 | `GameCore-Setup.exe` | open it, then *More info* > *Run anyway* if Windows asks |

The installer asks its questions on the TV and can be answered with a controller. Choose between:

- **Console**: the PC signs in by itself and opens GameCore. For a PC that lives under the TV.
- **Application**: GameCore opens from its shortcut and leaves the rest of the PC alone.

`gamecore-setup uninstall` puts the PC back as it was, and keeps your games and saves.

## Controls

| Press | To |
|---|---|
| Guide, twice | leave the game for GameCore; the game is suspended |
| Guide, held | open Discord over the game, or go back to it |
| Start + Select, held | the same as Guide twice, for a controller without that button |
| L1 + R1, held | go back to the built-in theme |

## Addons

Addons add pages that you open from your phone, at `https://` and the address shown on the TV, port `8443`.

| Addon | Does |
|---|---|
| `rom-manager` | sends games to the console |
| `bios-manager` | files BIOS and keys where each emulator wants them |
| `save-manager` | backs up, restores and moves saves |
| `rpcs3-manager` | sets up PS3 games one by one |

Tick them in the installer, or add one later:

```text
gamecore-addon list
gamecore-addon install rom-manager
```

They live in their own repositories, [for Linux](https://github.com/p4v1c/gamecore-addons) and [for Windows](https://github.com/p4v1c/gamecore-addons-windows), each with a template to write yours. How GameCore runs them: [docs/architecture/addons.md](docs/architecture/addons.md).

## Development

You need [Rust](https://rustup.rs), [Node 22 or later](https://nodejs.org) and a C compiler (`base-devel` on Manjaro, the Visual Studio Build Tools on Windows).

```text
npm install
npm run dev
```

Open <http://127.0.0.1:5173>. GameCore runs on a simulated PC, so nothing on yours changes. Without a controller, use the arrow keys, Enter and Escape.

| Part | Made with |
|---|---|
| Server | Rust |
| Interface | React |
| Windows and overlays | Electron |

| To | Read |
|---|---|
| change something | [CONTRIBUTING.md](CONTRIBUTING.md) |
| understand how it is made | [docs/architecture/](docs/architecture/README.md) |
| report a security problem | [docs/SECURITY.md](docs/SECURITY.md) |

## Licence

[GPL-3.0](LICENSE). GameCore comes without games, BIOS files or keys: use the ones you own.
