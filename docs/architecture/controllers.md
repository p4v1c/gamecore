# Controllers

Reads every pad, gives each a player number, keeps the gestures that leave a game, sets the pads up in the emulators, and runs the wizard for a pad SDL does not know.

## How it fits together

```
platform::PadReader (one thread, SDL2)
  └─ watch.rs ── every event
       ├─ gestures.rs ── leave.rs        Guide twice, Guide held, Start+Select held
       ├─ activity.rs ── power::on_input a hand is on a pad
       ├─ capture.rs ─── the wizard's socket
       └─ reconcile.rs ─ a pad came or left
            ├─ roster.rs, slots.rs       who holds which place, what is to be written
            ├─ names.rs, sdl_answers.rs  what SDL3 calls the pad
            └─ profiling.rs ── packs::pads  every emulator
```

| File | Answers |
|---|---|
| `mapping_base.rs`, `mapping_line.rs` | which mappings SDL is told, and which of the owner's are kept back |
| `inputs.rs` | which number "A" has, for an emulator that stores numbers |
| `snapshots.rs` | the mapping the owner made by hand in an emulator, which wins over ours |
| `autoconfig.rs` | the switch of the automatic setup, for the console and for each emulator |
| `screen.rs`, `battery.rs` | the page of the pads; levels and warnings |

A pass of `reconcile.rs` always has the same order: departures, places, names, places nobody holds taken out of the emulators, setup, announcement. What an emulator stores of one pad depends on the others, so a pass always starts from the beginning.

## Routes

All under `/api`. A refusal is a 200 with `ok: false` and a sentence.

| Route | |
|---|---|
| `GET /controllers/pads` | the connected pads. In the first 3 s of the server it waits for the first look |
| `GET /controllers/devices` | the accessories the packs know, plugged in or not |
| `GET`, `POST /controllers/autoconfig` | `{enabled, pack?}`; turned off, the pads are taken out of the emulators |
| `POST /controllers/mapping/start`, `commit`, `cancel`, `forget` | the wizard; `GET /controllers/mapping/saved` lists what it saved |
| `GET /ws/controllers/mapping` (websocket) | `ready`, `input` for each press and release, `ended`; `error` without a wizard |

Events: `gp:connected`, `gp:disconnected`, `gp:guide`, `gp:controllers`, `gp:battery`.

## Files

| File | |
|---|---|
| `backend/data/gamecontrollerdb.txt` | the community's mappings, of the release |
| `DATA/config/gamecontrollerdb_user.txt` | the owner's. Also read in `~/.local/share/gamecore/`, where the older editions kept it |
| `DATA/config/gamecontrollerdb.txt` | both joined: `SDL_GAMECONTROLLERCONFIG_FILE` of every game. Made again when needed |
| `DATA/config/controller-autoconfig.json` | the switch. A file that cannot be read counts as on |
| `DATA/config/controller-snapshots/<pack>/<vendor>_<product>.snap` | mappings made by hand, only read; also under the name of a pack this one replaced |

## What is surprising

- **SDL2 reads the pads on Manjaro, through `sdl2-compat`**, as on Windows. One reader for both systems, and it numbers buttons as the emulators do. Its HIDAPI drivers are off on Linux: they would write to the pad beside the game.
- **The guide button is read as a plain button.** SDL holds its own guide event for 250 ms, and two quick presses came as one.
- **A new mapping opens the pads again.** A pad that had another one gets its new guide button at once, without leaving.
- **An SDL that is asked is always a new process**, `gamecore probe-sdl`; so is Windows' old joystick API, `gamecore probe-joysticks`, which only Snes9x needs. One that lives on misses pads that came later, and a crash in it would end the server.
- **An SDL that hung is left alone for 10 s.** Else each pad would wait for it in its turn.
- **A pad has two names.** The one for a person may come from the community's file. The one for an emulator comes from SDL3 or was measured; without it an emulator that finds pads by name is left alone, because a wrong name is a dead pad and no message.
- **Some of the owner's mappings are kept but not told to SDL.** Those for a pad read by HIDAPI or XInput would break it in the emulators that number it by that driver.
- **Places close up only between games.** In a game, player 2 stays player 2 when player 1 leaves.
- **Five attempts, then nothing until the pad comes back.** Each pass starts several programs.
- **A launch waits for the setup** (`await_profiled`): an emulator reads its settings once. When no pad can be read, nothing waits.
- **The guide button on two pads within a second is a pair**: two people on a sofa reach for "leave" together.
- **A gesture never ends a game.** A failed suspend is said, and the game is left as it is.
- **Turning the setup off waits for the emulator being written**, and a setup in progress looks at the switch before each one: what was given back to the owner is not written again.
- **The wizard reads the rest of each axis again while it runs.** Some pads say nothing until they are touched, and a stick would look like a trigger.

## Seeing it on a real PC

`cargo run -p platform --example watch_pads` prints every pad and every event. The rules that only a real pad or a real SDL can show are in `contract/untested.d/controllers.json`.
