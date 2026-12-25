# Discord

Discord over a game: held, a button of the pad shows it; held again, the game comes back and the call goes on. The screen can be shared with the sound of the game and without the voices of the call. Spec 09 §1.8, §4.4, §5.

## Why it is not a session

A session that leaves the screen is frozen, and a frozen Discord cuts the call. So it is GameCore's own browser in a second program, started once, then hidden and shown. The feature knows three things: the switches, that program, and the game that was under it.

## Files

| File | Holds |
|---|---|
| `backend/src/discord/switches.rs` | `config/discord.json`: `enabled`, `signed_in`. Unreadable: Discord is off, the file is kept |
| `screen.rs` | open, hide, close, and what happens when the program dies |
| `under.rs` | the game under it, frozen and given back |
| `window.rs`, `line.rs` | the program and the connection to it |
| `share_sound.rs` | `gamecore share-sound --exclude <pid>` |
| `platform/src/windows/sound_capture.rs` | the recording |
| `electron/discord/main.js` | what `--discord` adds to the browser: show, hide, stay on Discord, share |
| `electron/discord/pipewire-sound.js`, `recorded-sound.js` | the sound of a share, Linux and Windows |
| `electron/discord/page-sound.js` | runs in the page, and adds that sound to the shared screen |

## Routes and event

| | |
|---|---|
| `GET /api/discord` | `enabled`, `signed_in`, `open` |
| `POST /api/discord/config` | `{"enabled": bool}`. Off ends the program |
| `POST /api/discord/open` | shows it, and answers once its window is up; at once when it is open already. 409 when switched off or while a game starts or the PC goes to sleep, 424 when the browser is missing, 503 when it could not start, died first, or has no window after 20 s |
| `discord:state` | the same body as the first, at each change |

`open: true` is sent before the game is frozen: the interface must have let go of the pad by then. `false` is sent last, once the game or the interface is in front and Discord is told to hide.

For the other features: `is_open`, `toggle`, `hide` (before a launch: the call goes on) and `close` (before a sleep or as GameCore ends: the call ends, the game stays suspended).

## The line

The server listens on a loopback port and gives the program `GAMECORE_DISCORD_PORT`, `GAMECORE_DISCORD_TOKEN` and `GAMECORE_DISCORD_SOUND`. The first line must be the token; whoever says anything else, or nothing for 5 s, is dropped. A standard input would do on Linux, but Electron has none on Windows.

| Order | Answer |
|---|---|
| `show` | `shown` |
| `hide` | |
| | `close`: the window, or the pad, asks to leave |
| | `account in`, `account out`: the page it is on tells |

There is no order to quit: the connection is cut, the program saves its cookies and ends. It also ends that way when the server is killed.

The other way round, a line that the program cuts is a crash, even when a process it started lives on: the game comes back at once, then what is left is killed after 3 s.

## The sound of a share

Chromium records everything or nothing, and with everything friends hear themselves. The two systems differ for now: P9 of [architecture.md](architecture.md), section 19, one recorder in Rust for both, is not taken.

- **Linux**: PipeWire gets one input more, linked to every program that plays except Discord. The page finds it by its name, and must never offer it as a microphone.
- **Windows**: the shell runs `gamecore share-sound`, which records all but the shell and its children (process loopback), and passes the frames to the page through a message port. The recording ends with the share, the page or the shell.

Without sound, for any reason, the screen is shared all the same. Microsoft documents process loopback from build 20348 on; it is there since Windows 10 2004, and refuses on an older one.

## The call goes before the game

Threads like any other wait their turn behind a game busy on every core, longer while the screen is shared, and the voices break up.

On Linux no rtkit may be there to grant real time:

- `/etc/security/limits.d/90-gamecore.conf` lets the player's PipeWire have it, from the next restart of the PC. It asks by itself. Every sound gains, the games' own included.
- `LimitRTPRIO=0:20` in `gamecore-backend.service` lets the server hand it on. `platform/src/linux/processes.rs` gives it to a `Launch` that `is_call`, which is Discord alone, and takes it for good from every other: a game must not go before the call.
- Chromium then asks for the thread that decodes the call, not for the one that hands it to PulseAudio. `soundFirst` in `electron/discord/main.js` does, with `chrt`.

Both files are written by the step `server` of the installer, so an update brings them and an uninstall takes them back.

Windows gives the threads that **play** a sound real time by itself, not those that receive, decode and send it. `platform/src/windows/processes/call.rs` raises these alone, by the names Chromium gives them, every 2 s for as long as Discord runs. Raising its whole processes was measured too: a shared screen then takes the processor from the game.

## Surprises

- A share needs a press on the page in the last 5 seconds, and one press is worth one share (`browser/permissions.js`).
- Windows keeps 30 ms of sound for a late reader. Without the "Pro Audio" priority a third of it was lost under a game.
- While Discord is asked to end it may show "are you sure?": the program calls `exit`, never `quit`.
- In application mode on a Wayland desktop, the system asks which screen to share: that window belongs to the desktop, and the pad does not reach it.

## Tried, and not

On a real Electron 45 without a screen, with a page in place of Discord's and a program that plays a note in place of the recorder: refused without a press; after one, the note is in the captured stream; the recorder ends with the share; another site is refused; the program ends with the server.

Not tried: the Windows recording itself (compiled, not run; to try first: a share begun while nothing plays, then a sound, because the shell gives up after 5 s without a first byte), the PipeWire links since the move (their tests pass), the real Discord, a pad, a screen.
