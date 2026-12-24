# Power

Standby, Rest mode, sleep and wake, the idle timers of the PC, and every way out of the console. Code: `backend/src/power/`, and `screen`, `sleep`, `power` in `platform/src/{interface,linux,windows,fake}/`.

| File | Holds |
|---|---|
| `stages.rs` | pure: what a tick or a press means, from the time |
| `rest_state.rs` | pure: what each word of the system means between two sleeps |
| `standby.rs` | does what `stages` says; the screen, the timers, the settings |
| `sleep.rs` | every sleep and every wake, whoever asked |
| `rest.rs` | Rest mode, closing the games, power off, the desktop |
| `idle_timers.rs`, `saving.rs`, `note.rs` | what the PC had before, on the disk before it is changed |
| `wake_rights.rs` | which pads may wake the PC |
| `complaints.rs` | a refusal said once, not at every tick |

## Routes

| Route | Does |
|---|---|
| `GET /api/power/state` | `{resting, resumes, sleeping}` |
| `POST /api/power/rest` | closes the games, then sleeps; answers after the wake where the system says so. 409 when one is on its way, 503 with a sentence when the PC refuses |
| `POST /api/power/close`, `/close-games` | one function, two names: `{forced, survivors}`. Body `{"leaving": true}`: the caller stops GameCore next, so launches stay refused (a minute at most) |
| `POST /api/power/shutdown`, `/reboot` | closes the games, then asks the PC. By force on a console only: an application must let the owner save his work |
| `GET /api/standby`, `POST /api/standby/config` | the state and the four settings |
| `POST /api/standby/dark` | the interface is black: the screen may go off |
| `POST /api/standby/exit` | wakes, whatever the state says |
| `POST /api/standby/desktop` | `{"active": true}` before the desktop is shown: timers given back, suspended windows minimised, and on a Linux console, where the desktop is another session, the games closed instead |

Events: `standby:screensaver`, `standby:sleep`, `standby:exit`, `power:sleeping`, `power:resumed {resumes}`. One sent to nobody is lost: after each connection the interface asks `GET /api/standby` and `GET /api/power/state` again.

## A sleep

| Step | Linux | Windows |
|---|---|---|
| Who says it | logind, also for the sleep we asked | Windows, for the sleeps it decides; Rest mode does the work before it asks |
| Time given | 12 s, under the 15 s of our logind drop-in | 1.5 s, under the 2 s Windows waits |
| Held back by | a delay lock: a file descriptor, closed when `SleepHold` is dropped | its callback, 1.8 s at most |

`go_to_sleep`: `power:sleeping`, gate closed, then side by side the games and Discord (its program ends, and a call with it), the pads off, and on Linux the mark of the wake log. What is not done in time is done after the wake.

`wake_up`: sweep again, gate open, screen on and `standby:exit`, wait for the link of the TV (10 s), the confirmed display mode, wait for the picture (`wake_settle_secs`), then `power:resumed`, the interface in front, the pads set up again, the wake rights. One step that fails costs that step only.

Modern Standby has no call: the screen goes off with nothing held, and any input ends it. So the input must be still for 2 s (15 s at most), a screen that comes back within 5 s is put out again (3 times), and a press counts as a wake only 3 s after the sleep began. `SetSuspendState` is never called there: it hibernates.

A PC that accepts to sleep and never says that it woke is taken for awake after 60 s, and gets the whole wake. Not in Modern Standby, whose clock runs in the sleep.

## Files

| File | Holds |
|---|---|
| `config/standby.json` | the four settings; unknown keys stay. Read value by value, brought into range on reading too |
| `config/display-timeout-handoff.json` | the idle timers of the owner: `{"previous": "900"}` on Linux, `{"windows_timeouts": {...}}` on Windows. No file: nothing was taken |
| `config/power-plan-handoff.json` | Windows: the plan before Power saver |

Do not write a note over another: the second value is ours, and the owner's would be lost. A note that cannot be written stops the change, and so does one that cannot be read: it is neither deleted nor replaced. `gamecore release-power` gives both back without the server, for the uninstallers.

## Not as in the present editions

| Before | Now |
|---|---|
| a note that could not be read counted as none, and was then replaced or deleted | nothing is changed until it can be read |
| a `wake_settle_secs` that is no number stopped the wake with the TV black | the value is replaced by its default |
| the Linux note was written in place, and a note that failed did not stop the change | written by rename; no note, no change |
| a Linux release that failed lost the note | the note stays for the next time |
| a launch could slip in between `/power/close` and the stop | `{"leaving": true}` |
| a PC without any sleep closed the games, then refused | refuses first |
| `sudo cpupower` ran at every wake, also where there is no such governor | asked only for a change the processor can make |
| the sentence of a lost wake reopened launches and left the interface black | the whole wake |

## Tests

The pure files hold their own tables. `backend/src/power/tests/` runs the feature on a fake PC; `/api/dev/sleep-kind`, `sleep`, `wake`, `screen-on`, `screen-off`, `input-idle`, `idle-timers`, `power-plan` are what it does by itself. The fake PC refuses to sleep until `sleep-kind` says otherwise, as the one of the recordings. The lock of logind is tried on a private D-Bus.

Only a real PC shows: Modern Standby, a TV that takes its time after a wake, a pad that calls back as its link ends.
