# Launching, freezing and ending a game

Two promises: a save is never lost, and a game never runs without its server knowing it.

One limit of the second, on Linux, as in the Python editions: a program that moves into a process group of its own **and** whose starter then leaves is not followed. Daemons do exactly that (a sound server, a file system helper): counting them as the game would keep an empty screen "in game" for ever. Windows has no such case, the job holds them all.

## Which file does what

| File in `backend/src/launch/` | Holds |
|---|---|
| `mod.rs` | the functions other features call |
| `pipeline.rs` | a launch, from the press to `game:started` |
| `preparation.rs` | what is checked, then what is written, before the program starts |
| `spawn.rs` | the environment, the row written before the start, the start |
| `sessions.rs` | what runs and what is suspended, the gate, the run numbers. The only state |
| `session_file.rs` | `config/session.json`, in the layouts of both Python editions |
| `switching.rs` | suspend, resume, one game for another |
| `ending.rs` | the end of a game. Nothing else ends one |
| `ending/kept_settings.rs` | the settings an emulator writes over when its window is closed |
| `watcher.rs` | notices a game that ended by itself |
| `adoption.rs` | finds the games of the former server |
| `window.rs` | who is in front: the game or the interface |
| `cover.rs`, `cover/` | the picture over a game that loads, and when it leaves |
| `fake_game.rs` | only with the feature `fake`: the game of the tests, a real process without a window |

The system's side is in `platform/src/<system>/`: `processes` (a tree of processes), `game_windows` (its windows), `desktop_access` (whether the TV shows our desktop).

## A launch

1. The gate: one launch at a time, one game on the screen. The claim and the run number are taken in one step. A dropped claim frees the place, whatever went wrong.
2. The screen is lit, because a refusal has to be read too. Then the refusals. Nothing else has been touched yet.
3. The preparation. Only the saves can refuse the launch here; a slow or broken step is left out, and its `Deadline` stops it from writing later.
4. The row in `session.json`, **then** the process, then the row again with the process. Without the first row there is no launch: a server cut a moment later would know nothing of the game nor of its saves.
5. `game:started`, the window brought to the front, `game:presented`, the cover.

A MAME command file or a shortcut is read by the emulator long after it was checked: `ports::hold` opens it before the preparation, and it stays open until the game is over. Windows lets nobody change it meanwhile; Linux cannot forbid it.

A failure at any step, a panic too, gives the saves back, frees the place and sends `game:failed`.

## States

A session is `Foreground` or `Background` (frozen). Two marks go beside it: `closing`, so that a game closed twice is asked once, and `ending`, so that what it held is given back once. `sessions.rs` keeps them behind a lock held for a few instructions, and one asynchronous lock, `moves`, for the suspends and resumes, which must not cross.

At most two programs live at once, the suspended ones among them, or three from 15 GiB of memory. The Python editions ask for 16, which a PC sold with 16 GB never reports.

While a launch is being prepared `launch::session` does not show it yet, although its saves are being placed. What must not happen beside it asks `launch::check_free`.

The run number goes up by one for each launch. It is written in `session.json` and kept through a restart, because the saves placed for a game are named by it. When placing the saves takes too long, the number is not used again: the late work gives back what it placed under a number no other game has.

## An end

Always the same order: thaw, ask to close when the pack says so (`savesOnClose`), wait for a late save (`lateSave`), end by force, put the settings back, give the saves back, forget the session, count the play time, `game:finished`. The hours go to the profile that started the game: an application stays open when another one takes over.

- Before a sleep the waits are those of `Sleep::sweep_budget`, and no late save is waited for.
- `end_all` ends what runs at once. A launch still being prepared is waited for beside it, and ended as soon as it is a game: it may wait for its pads longer than the PC waits to sleep.
- A game that does not end keeps its place, and may be closed again.
- The sessions left are never dropped while a process lives.

## A server that is cut

`backend/tests/pipeline.rs` cuts the real server at each of these points and starts another one.

| Cut at | What the next server does |
|---|---|
| `launch:intent` | nothing started: the row goes away, the saves are given back |
| `launch:spawned`, `launch:saved` | finds the game and goes on |
| `suspend:frozen` | thaws it: the screen was still its own |
| `ending:asked` ... `ending:forgotten` | the game has ended: starts clean |

How a tree is found again:

- **Linux**: its process group, checked by the boot and the start date of the leader, or the name in the environment of its processes (`GAMECORE_JOB`).
- **Windows**: the name of its job. The name lives as long as a handle is open, so the game's first process holds one; a launcher that leaves passes it on.

## Windows and Linux

| | Linux | Windows |
|---|---|---|
| The tree | process group, and all its descendants | job |
| Freeze | `SIGSTOP` | `NtSuspendProcess` |
| Order of a suspend | freeze, then show the interface | show the interface, then freeze: a frozen window in front holds the pad |
| Asking to close | `SIGTERM`, or its window for a Flatpak | its window |
| Rights | the player's | the server's, or with `as_user` those of the player's shell |

A freeze takes the whole tree or none of it. On Linux a helper of another user, which refuses the signal, is left out and logged.

## The cover

It leaves on the signal of the pack (`launch.ready`) or of the script of a port (`gamecore-ready-*`), then waits for the full screen and for the first picture of the game. A port that names no hand-over must have been black first: what it shows before is its loader.

On Windows any window of the job counts: the classes in the packs are those of X11. A program of `launch.fullscreen.ignore` counts only while it fills the monitor, for the cover as for the front.

## Trying it

- `cargo test -p backend --features fake launch` and `--test pipeline`: real processes, no window.
- `GAMECORE_FAKE_GAME` makes the fake game save late, refuse to close, start a child and leave, or end by itself: see `fake_game.rs`.
- The windows of Linux, on a real desktop: see the top of `platform/src/linux/game_windows/tests.rs`. It passed on Plasma (Wayland) and on openbox (X11).
- The code of Windows is compiled and checked by clippy. It has not run yet.
