# The present editions against the new one

Measured on 2026-12-25 in virtual machines. A VM is not a real PC: read the columns against each other, not as what a console in a living room does.

| Column | What it is |
|---|---|
| Python on Manjaro | the published 1.3.70, Electron 31.7.7 |
| Python on Windows | the published 0.1.12, Electron 31 |
| Rust on Manjaro, on Windows | commit 7cd1326 packed by `npm run package` as v2.0.0, Electron 45.8.2 |

Each cell: median (lowest to highest, number of runs). "The runs overlap" means that the runs do not tell the two apart, whatever the medians.

## Manjaro

<!-- linux -->
| Row | Unit | Python 1.3.70 | Rust | Rust against Python |
|---|---|---|---|---|
| **The installed console** | | | | |
| Sign-in to home on screen | s | 8.20 (7.78 to 8.47, 6) | 5.70 (5.55 to 6.40, 7) | 1.4 times less |
| Start of the system to home on screen | s | 16.4 (16.0 to 18.5, 6) | 13.8 (13.6 to 14.4, 7) | 1.2 times less |
| Memory at rest: server | MiB | 85.0 (84.1 to 85.3, 6) | 23.6 (23.4 to 23.7, 7) | 3.6 times less |
| Memory at rest: interface | MiB | 366 (363 to 370, 6) | 372 (370 to 374, 7) | **2 % more** |
| Memory at rest: together | MiB | 451 (448 to 454, 6) | 396 (394 to 397, 7) | 1.1 times less |
| Processor at rest: server | % of one core | 0.36 (0.35 to 0.38, 6) | 0.10 (0.067 to 0.12, 7) | 3.6 times less |
| Processor at rest: together | % of one core | 7.45 (7.29 to 7.53, 6) | 5.91 (4.04 to 6.96, 7) | 1.3 times less |
| Launch request to game started | ms | 309 (245 to 388, 6) | 246 (213 to 334, 7) | the runs overlap |
| Memory behind a game: server | MiB | 95.7 (83.9 to 101, 6) | 70.9 (63.3 to 102, 7) | the runs overlap |
| Memory behind a game: together | MiB | 562 (550 to 571, 6) | 524 (501 to 562, 7) | the runs overlap |
| Processor behind a game: together | % of one core | 8.77 (8.54 to 8.88, 6) | 2.65 (2.60 to 2.68, 7) | 3.3 times less |
| **The server alone** | | | | |
| Start to first answer, file cache empty | ms | 997 (974 to 1,631, 5) | 62.2 (57.8 to 75.4, 5) | 16.0 times less |
| Start to first answer | ms | 760 (519 to 908, 5) | 17.6 (16.0 to 26.6, 5) | 43.1 times less |
| Start to first answer, 2000 games | ms | 678 (642 to 729, 5) | 10.0 (9.09 to 10.8, 5) | 67.6 times less |
| First list of 2000 games, folder read | ms | 76.8 (68.5 to 86.1, 5) | 9.32 (6.44 to 9.72, 5) | 8.2 times less |
| Launch request to game started, empty game | ms | 143 (139 to 163, 5) | 25.4 (21.8 to 27.7, 5) | 5.6 times less |
| Memory at rest | MiB | 87.5 (87.4 to 88.1, 5) | 25.9 (25.3 to 26.1, 5) | 3.4 times less |
| Memory at rest, 2000 games | MiB | 92.5 (92.2 to 93.3, 5) | 35.8 (35.5 to 37.9, 5) | 2.6 times less |
| Processor at rest | % of one core | 0.25 (0.23 to 0.27, 5) | 0.13 (0.12 to 0.15, 5) | 1.9 times less |
| `/ready` median | ms | 0.69 (0.69 to 0.89, 5) | 0.17 (0.13 to 0.17, 5) | 4.2 times less |
| `/ready` p95 | ms | 1.14 (0.91 to 2.16, 5) | 0.37 (0.34 to 0.40, 5) | 3.1 times less |
| `/systems` median | ms | 1.51 (1.46 to 1.91, 5) | 0.63 (0.57 to 0.65, 5) | 2.4 times less |
| `/systems` p95 | ms | 1.91 (1.76 to 3.04, 5) | 1.00 (0.87 to 1.04, 5) | 1.9 times less |
| `/systems/nes/games` median | ms | 0.94 (0.87 to 1.25, 5) | 0.28 (0.27 to 0.29, 5) | 3.3 times less |
| `/systems/nes/games` p95 | ms | 1.19 (1.07 to 2.04, 5) | 0.49 (0.45 to 0.54, 5) | 2.4 times less |
| `/playtime` median | ms | 0.74 (0.63 to 1.12, 5) | 0.21 (0.19 to 0.23, 5) | 3.4 times less |
| `/playtime` p95 | ms | 0.94 (0.70 to 1.50, 5) | 0.41 (0.34 to 0.50, 5) | 2.3 times less |
| `/profiles` median | ms | 12.8 (12.4 to 13.7, 5) | 0.22 (0.22 to 0.24, 5) | 57.0 times less |
| `/profiles` p95 | ms | 15.6 (14.5 to 19.2, 5) | 0.36 (0.28 to 0.41, 5) | 43.2 times less |
| `/themes` median | ms | 2.17 (2.09 to 2.33, 5) | 0.44 (0.44 to 0.49, 5) | 4.9 times less |
| `/themes` p95 | ms | 2.76 (2.49 to 2.84, 5) | 0.67 (0.57 to 0.78, 5) | 4.1 times less |
| `/covers/...` median | ms | 1.34 (1.24 to 1.46, 5) | 0.39 (0.38 to 0.46, 5) | 3.4 times less |
| `/covers/...` p95 | ms | 1.80 (1.61 to 2.10, 5) | 0.64 (0.51 to 0.74, 5) | 2.8 times less |
| `/ready` median, 2000 games | ms | 0.64 (0.58 to 0.70, 5) | 0.15 (0.15 to 0.16, 5) | 4.3 times less |
| `/ready` p95, 2000 games | ms | 0.94 (0.79 to 0.97, 5) | 0.34 (0.24 to 0.43, 5) | 2.8 times less |
| `/systems` median, 2000 games | ms | 1.52 (1.37 to 1.67, 5) | 4.71 (4.59 to 4.91, 5) | **3.1 times more** |
| `/systems` p95, 2000 games | ms | 2.04 (1.73 to 2.39, 5) | 6.66 (5.96 to 7.16, 5) | **3.3 times more** |
| `/systems/nes/games` median, 2000 games | ms | 52.0 (51.0 to 57.6, 5) | 1.28 (1.17 to 1.40, 5) | 40.5 times less |
| `/systems/nes/games` p95, 2000 games | ms | 116 (105 to 124, 5) | 5.49 (5.21 to 5.88, 5) | 21.2 times less |
| `/playtime` median, 2000 games | ms | 22.4 (22.0 to 23.7, 5) | 0.17 (0.17 to 0.18, 5) | 134.9 times less |
| `/playtime` p95, 2000 games | ms | 29.1 (28.3 to 32.0, 5) | 0.31 (0.29 to 0.33, 5) | 95.5 times less |
| `/profiles` median, 2000 games | ms | 25.9 (13.9 to 30.2, 5) | 0.19 (0.18 to 0.21, 5) | 136.3 times less |
| `/profiles` p95, 2000 games | ms | 53.5 (51.0 to 61.0, 5) | 0.27 (0.23 to 0.32, 5) | 197.6 times less |
| `/themes` median, 2000 games | ms | 2.21 (2.06 to 2.53, 5) | 0.44 (0.44 to 0.45, 5) | 5.0 times less |
| `/themes` p95, 2000 games | ms | 2.75 (2.43 to 3.44, 5) | 0.62 (0.60 to 0.65, 5) | 4.4 times less |
| `/covers/...` median, 2000 games | ms | 1.31 (1.18 to 1.51, 5) | 0.31 (0.28 to 0.34, 5) | 4.2 times less |
| `/covers/...` p95, 2000 games | ms | 1.66 (1.38 to 2.75, 5) | 0.40 (0.38 to 0.44, 5) | 4.2 times less |
| **Install and update** | | | | |
| Install, console alone | s | 114 (110 to 123, 6) | 33.0 (23.2 to 38.5, 6) | 3.5 times less |
| ... received from the internet | MiB | 549 (549 to 549, 6) | 20.0 (20.0 to 20.0, 6) | 27.5 times less |
| ... disk used | MiB | 1,336 (1,317 to 1,348, 6) | 342 (316 to 344, 6) | 3.9 times less |
| ... folder of GameCore | MiB | 631 (631 to 631, 6) | 324 (324 to 324, 6) | 1.9 times less |
| Update: order to the new server | s | 9.55 (9.00 to 9.90, 4) | 20.5 (18.7 to 20.7, 5) | **2.1 times more** |
| ... of it, no answer | s | 2.65 (2.30 to 3.00, 4) | 0.50 (0.40 to 0.50, 5) | 5.3 times less |
| Update: order to home on screen | s | 13.6 (13.4 to 25.6, 4) | 25.6 (23.1 to 25.9, 5) | the runs overlap |
| **Build and tests** | | | | |
| Build of a release | s | 35.9 (35.9 to 35.9, 1) | 340 (340 to 340, 1) | **9.5 times more** |
| Tests of the server | s | **not measured** | 438 (438 to 438, 1) |  |
| Tests of the interface and the shell | s | 39.1 (39.1 to 39.1, 1) | 39.3 (39.3 to 39.3, 1) | **1 % more** |
<!-- end -->

With one console (`nes`, RetroArch and its core) and the media index, the install was timed once each: Python 219 s, 667 MiB received, 1,636 MiB of disk; Rust 53 s, 138 MiB received, 538 MiB of disk.

| To download, MiB | Python 1.3.70 | Rust |
|---|---|---|
| Installer | 74.9, and 18.2 for the archive it fetches | 137.9, all in it |
| Update | 6.5 | 137.9 |

## Windows

<!-- windows -->
| Row | Unit | Python 0.1.12 | Rust | Rust against Python |
|---|---|---|---|---|
<!-- end -->

## Rust on Manjaro against Rust on Windows

Memory is not compared: PSS on Linux, private working set on Windows.

<!-- systems -->
| Row | Unit | Rust on Manjaro | Rust on Windows | Windows against Linux |
|---|---|---|---|---|
| **The installed console** | | | | |
| Sign-in to home on screen | s | 5.70 (5.55 to 6.40, 7) | **not measured** |  |
| Start of the system to home on screen | s | 13.8 (13.6 to 14.4, 7) | **not measured** |  |
| Memory at rest: server | MiB | 23.6 (23.4 to 23.7, 7) | **not measured** |  |
| Memory at rest: interface | MiB | 372 (370 to 374, 7) | **not measured** |  |
| Memory at rest: together | MiB | 396 (394 to 397, 7) | **not measured** |  |
| Processor at rest: server | % of one core | 0.10 (0.067 to 0.12, 7) | **not measured** |  |
| Processor at rest: together | % of one core | 5.91 (4.04 to 6.96, 7) | **not measured** |  |
| Launch request to game started | ms | 246 (213 to 334, 7) | **not measured** |  |
| Memory behind a game: server | MiB | 70.9 (63.3 to 102, 7) | **not measured** |  |
| Memory behind a game: together | MiB | 524 (501 to 562, 7) | **not measured** |  |
| Processor behind a game: together | % of one core | 2.65 (2.60 to 2.68, 7) | **not measured** |  |
| **The server alone** | | | | |
| Start to first answer, file cache empty | ms | 62.2 (57.8 to 75.4, 5) | **not measured** |  |
| Start to first answer | ms | 17.6 (16.0 to 26.6, 5) | **not measured** |  |
| Start to first answer, 2000 games | ms | 10.0 (9.09 to 10.8, 5) | **not measured** |  |
| First list of 2000 games, folder read | ms | 9.32 (6.44 to 9.72, 5) | **not measured** |  |
| Launch request to game started, empty game | ms | 25.4 (21.8 to 27.7, 5) | **not measured** |  |
| Memory at rest | MiB | 25.9 (25.3 to 26.1, 5) | **not measured** |  |
| Memory at rest, 2000 games | MiB | 35.8 (35.5 to 37.9, 5) | **not measured** |  |
| Processor at rest | % of one core | 0.13 (0.12 to 0.15, 5) | **not measured** |  |
| `/ready` median | ms | 0.17 (0.13 to 0.17, 5) | **not measured** |  |
| `/ready` p95 | ms | 0.37 (0.34 to 0.40, 5) | **not measured** |  |
| `/systems` median | ms | 0.63 (0.57 to 0.65, 5) | **not measured** |  |
| `/systems` p95 | ms | 1.00 (0.87 to 1.04, 5) | **not measured** |  |
| `/systems/nes/games` median | ms | 0.28 (0.27 to 0.29, 5) | **not measured** |  |
| `/systems/nes/games` p95 | ms | 0.49 (0.45 to 0.54, 5) | **not measured** |  |
| `/playtime` median | ms | 0.21 (0.19 to 0.23, 5) | **not measured** |  |
| `/playtime` p95 | ms | 0.41 (0.34 to 0.50, 5) | **not measured** |  |
| `/profiles` median | ms | 0.22 (0.22 to 0.24, 5) | **not measured** |  |
| `/profiles` p95 | ms | 0.36 (0.28 to 0.41, 5) | **not measured** |  |
| `/themes` median | ms | 0.44 (0.44 to 0.49, 5) | **not measured** |  |
| `/themes` p95 | ms | 0.67 (0.57 to 0.78, 5) | **not measured** |  |
| `/covers/...` median | ms | 0.39 (0.38 to 0.46, 5) | **not measured** |  |
| `/covers/...` p95 | ms | 0.64 (0.51 to 0.74, 5) | **not measured** |  |
| `/ready` median, 2000 games | ms | 0.15 (0.15 to 0.16, 5) | **not measured** |  |
| `/ready` p95, 2000 games | ms | 0.34 (0.24 to 0.43, 5) | **not measured** |  |
| `/systems` median, 2000 games | ms | 4.71 (4.59 to 4.91, 5) | **not measured** |  |
| `/systems` p95, 2000 games | ms | 6.66 (5.96 to 7.16, 5) | **not measured** |  |
| `/systems/nes/games` median, 2000 games | ms | 1.28 (1.17 to 1.40, 5) | **not measured** |  |
| `/systems/nes/games` p95, 2000 games | ms | 5.49 (5.21 to 5.88, 5) | **not measured** |  |
| `/playtime` median, 2000 games | ms | 0.17 (0.17 to 0.18, 5) | **not measured** |  |
| `/playtime` p95, 2000 games | ms | 0.31 (0.29 to 0.33, 5) | **not measured** |  |
| `/profiles` median, 2000 games | ms | 0.19 (0.18 to 0.21, 5) | **not measured** |  |
| `/profiles` p95, 2000 games | ms | 0.27 (0.23 to 0.32, 5) | **not measured** |  |
| `/themes` median, 2000 games | ms | 0.44 (0.44 to 0.45, 5) | **not measured** |  |
| `/themes` p95, 2000 games | ms | 0.62 (0.60 to 0.65, 5) | **not measured** |  |
| `/covers/...` median, 2000 games | ms | 0.31 (0.28 to 0.34, 5) | **not measured** |  |
| `/covers/...` p95, 2000 games | ms | 0.40 (0.38 to 0.44, 5) | **not measured** |  |
| **Install and update** | | | | |
| Install, console alone | s | 33.0 (23.2 to 38.5, 6) | **not measured** |  |
| ... received from the internet | MiB | 20.0 (20.0 to 20.0, 6) | **not measured** |  |
| ... disk used | MiB | 342 (316 to 344, 6) | **not measured** |  |
| ... folder of GameCore | MiB | 324 (324 to 324, 6) | **not measured** |  |
| Update: order to the new server | s | 20.5 (18.7 to 20.7, 5) | **not measured** |  |
| ... of it, no answer | s | 0.50 (0.40 to 0.50, 5) | **not measured** |  |
| Update: order to home on screen | s | 25.6 (23.1 to 25.9, 5) | **not measured** |  |
| **Build and tests** | | | | |
| Build of a release | s | 340 (340 to 340, 1) | **not measured** |  |
| Tests of the server | s | 438 (438 to 438, 1) | **not measured** |  |
| Tests of the interface and the shell | s | 39.3 (39.3 to 39.3, 1) | **not measured** |  |
<!-- end -->

## What is not to the credit of Rust

- **The interface.** It is Electron in both, another version of it, with a lighter interface in it. Its memory is the same to 2 %. The processor at rest and most of the processor behind a game are the interface's too.
- **Sign-in to home.** The server is ready long before the home is drawn in both editions. What is won comes from the server, the new session and the lighter interface together; the runs do not tell the shares apart.
- **Install.** The Rust installer carries its Electron and needs no Python, no `npm` and no compiler. Most of the time won is what is no longer downloaded, not a faster program.
- **First answer.** The Rust server answers first and does part of its preparation after. The Python one prepares before it answers.

## Where Rust is slower, or no better

- `GET /systems` with 2000 games. Rust counts the games of each tile at every request and sends the number (`gameCount`); Python does not send it. The home screen asks for it once, so 5 ms are not seen.
- An update takes twice as long: its archive holds the whole shell and is 20 times larger, and the new version is unpacked and tried before the old one stops. The time without an answer is shorter.
- A build takes far longer, and so do the tests of the server, which are compiled first.
- With a real game the time to `game:started` is mostly the emulator's, and the runs overlap. So do those of the memory behind a game.

## Method

- Four processors and 4 GB for every machine, at most 2.3 processors of the PC, lowest priority; one machine on at a time. PC: Core i7-1165G7, 32 GB, VirtualBox 7.1. Its owner may have used it: the load of the PC was noted at each run, from 1.4 to 3.6 on Manjaro.
- Each edition was installed once from its own installer, with one console and 31 copies of one free game, then kept as a snapshot without a way to the internet. Every run starts from that snapshot, and the two editions take turns, each first every second time.
- Home on screen: the screen of the machine was filmed from the PC, a picture each 0.1 to 0.2 s. The home is there from the first picture that stays the same until the end. The sign-in is the start of the session's process in the machine.
- Memory and processor: `measure.mjs rest` and `game`, one minute, after more than one minute of quiet. The server of the Python edition is the whole less the interface, because its overlay helper is a child of Electron.
- The server alone: `measure.mjs start` and `server`, both editions in the same machine with the console stopped, on the sandbox of `contract/make-sandbox.mjs`. 300 requests a route.
- Update: the archive already on the PC, so no download is in it. The two "next versions" are the same code under a higher number.
- Build and tests: on the PC and not in a machine, 3 jobs, without the network, libraries already downloaded, no compiled file kept. Python: interface, two archives and the installer, as its release workflow does. Its suites and the ones of Rust are not the same tests.

## Runs left out, and why

- Manjaro, one install and update of Python: a download failed and the installer took another Electron (31.0.0).
- Manjaro, the machine itself broke down four times: its disk lost by VirtualBox, the kernel of the guest failing before the screen started (Rust), the same kernel hanging while it closed VirtualBox's USB tablet (Rust), and an update of Python that ended on a black screen, cause not known. After one install, Python did not answer within 5 minutes of its restart: cause not known either. Each was run again.
- Manjaro, one launch of Rust came without its bezel, in the first of seven turns. The turn is counted. The cause is not known.

## Not measured

- A real PC: no pad, no sound card, no graphics card were there. Nothing here says how a game runs.
- The start of a console without the time of the machine's own firmware is given; from the power button on a real PC it is not.
