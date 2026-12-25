# Installer on Linux

Arch Linux, Manjaro and what is made from them. The order of events, the record and the update are in [setup.md](setup.md) and [update.md](update.md); this page is what only Linux has. Code: `setup/src/linux/`, `helper/`. The texts it writes: `install/linux/`.

| File | What it does |
|---|---|
| `mod.rs` | the list of the steps, and what the engine asks of the system |
| `pc.rs`, `written.rs` | asking programs, writing files, putting them back |
| `account.rs` | the player's account, and running something in it |
| `packages.rs`, `graphics.rs` | pacman, and the driver of the graphics card |
| `root_programs.rs`, `sudoers.rs` | what runs as root, and who may start it |
| `file_steps.rs`, `services.rs`, `input.rs`, `web_front.rs`, `network_name.rs`, `menu.rs`, `data_volume.rs` | the other steps |
| `sign_in.rs` | the PC starts into GameCore |
| `former.rs` | what the Python edition left |
| `replacing.rs` | stop, start, refresh, guard, for an update |
| `session/` | `gamecore-session`: the console, the application, and which of the two the PC opens |

## Where things are

| Place | Owner | Holds |
|---|---|---|
| `/opt/GameCore` | root | the release. Of the player: only the folders of an old install whose data is inside |
| `/userdata` | player | games, saves, settings. A btrfs volume of its own where the disk is btrfs: a snapshot of the system that is put back does not take the saves back in time |
| `/var/lib/gamecore` | root | the record, the lock, the update's folder, `previous-session`, `rearm-console`, `helper-packages`, `helper-gamemode` |
| `/usr/lib/gamecore` | root | copies of the three programs root runs, and of every `pack.json` |
| `/var/cache/gamecore` | player | the download of an update |
| `/usr/local/bin/gamecore-*` | root | the commands people type |
| `/etc/security/limits.d/90-gamecore.conf` | root | the right of the sound to go before the games: [discord.md](discord.md) |
| `/etc/systemd/user` | root | `gamecore-session.target`, `gamecore-ui.service` |
| `/run/gamecore/at-work` | root | the number of the process that replaces GameCore, for as long as it lives |
| `<XDG_RUNTIME_DIR>/gamecore` | player | `session.env` (which screen is GameCore's) and the notes between session, interface and server |

## What runs as root

The server and the interface run as the player. What needs root is asked with `sudo -n`, by whole command lines in `/etc/sudoers.d/gamecore`: no pattern, no program without its words. The file is read by `visudo` before it is put in place, because one wrong file there leaves the PC without anybody who can be root.

`gamecore-helper` knows three verbs without a word (`suspend`, `poweroff`, `reboot`) and six with the id of a pack (`install-packages`, `remove-packages`, `udev`, `remove-udev`, `host-access`, `remove-host-access`). It reads what they mean in root's own copy of the catalogue, clears its environment and refuses everything else.

Do not make root run, or read orders from, a file in a place the player can write. The Python edition had `sudo` lines for scripts of a program folder that was the player's, who could write another script there. `refuse_a_place_of_others` looks at the file and at every folder above it, and refuses links. That is also why an install under a home folder is refused.

An update is started by `gamecore-update.service`, whose command line is fixed: the server cannot name another archive. The archive is copied where only root writes, and its signature is checked on the copy.

What must be written in the player's folder is written in the player's account (`Pc::ask_as_player`): root following a path there can be led elsewhere by a link.

## Add something

| To add | Do |
|---|---|
| a file of the system | a `Wanted` in the `files` of a `FileStep`. The record keeps what was there, uninstalling puts it back. A path with `gamecore` in it is ours, whatever it held |
| a unit | its text in `install/linux/`, with `@ROOT@`, `@DATA@`, `@PLAYER@`, `@PORT@`, `@LAN_PORT@`, `@CONSOLE_MODE@`. It goes into the program when it is built: a file read from a folder at install time could be another one |
| a service of the system to switch on | a line in `services::all`. One that was on before is not ours and is never switched off |
| something an update must bring too | the step in `replacing::steps`. It must not ask the network nor wait for a unit: the guard runs it while the PC starts |
| a right | a line in `sudoers.rs`, whole; better a verb of the helper |

`packages.rs` always asks for `pacman -Syu` with what is missing. Installing one package beside old libraries breaks programs; the owner sees both lines in `--dry-run`.

## Two modes

| | Console | Application |
|---|---|---|
| Who starts it | SDDM signs the player in to `gamecore-session` | the icon runs `gamecore-session open` |
| Server, Caddy | with the PC | with GameCore, by the sudo lines for exactly these units |
| Units of the addons | with the sign-in | links moved to `gamecore-session.target.wants` |
| The end | the interface ends, SDDM signs in again | everything that was started is stopped, games first |
| Left alone | the owner's settings of the desktop | also their Caddy site, their SSH, their processor's speed |

The steps that are `is_console_only` make the difference. A change of mode undoes them. The owner's Caddy site, which a console puts aside, comes back at that moment too, and GameCore's page goes.

### The console's session

- KWin for X11, else openbox with picom. It gets its own `XDG_CONFIG_HOME` with every key taken out: Alt+Tab or Meta would take the player out of GameCore with no way back for a pad. The player's settings are not touched, because the same account opens a desktop too.
- A window manager that falls four times in a minute is given up. Ending the session instead would sign in again for ever.
- The interface missing twice in a row ends the session, except while `at-work` is there: an update stops it too.
- The change to the desktop is made by the session once its units are stopped. Made by the interface, whose unit systemd was ending, it was lost every time.

### Which session opens

`gamecore-session select` writes `/etc/sddm.conf.d/zz-gamecore-autologin.conf`. SDDM reads **every** file there whatever its extension, then `/etc/sddm.conf`, and the last value wins: no copy may be left in that folder, and after each write the answer is read again. When another file wins, it is named, the exit code is 1 and the screen stays as it is.

`desktop --once` leaves `rearm-console`; `gamecore-rearm-console.service` gives the PC back to GameCore at its next start, before the display manager, and deletes the note even when it fails.

## Replacing GameCore

`stop_all` writes `at-work`, then stops the interface and the server. Caddy and the addons stay: they are not in the program folder. `start_all` starts the interface only into a session that is open. When the session of the Python edition is on the screen, the display manager is stopped for the time of the change: that session ends with its interface, and would sign in again in the middle.

`refresh` runs the steps of `replacing::steps` that the record knows. Only a version knows its own units: after `rollback` the program that runs is not the one in the folder, and hands over to it.

## A PC the Python edition installed

Its `manifest.env` becomes the step `former-install` of the record. That step belongs to nobody: it stays until the end of an uninstall, because the account and the packages, undone last, read it. `former.rs` deletes files under the name `former-files`.

That edition noted neither its files nor its mode in a way that lasts: the engine writes the new mode into the record before it undoes the console. A step that has to know what was there therefore looks at the PC:

| Step | It is the former edition's when |
|---|---|
| a `FileStep` | one of its files with `gamecore` in the path is there |
| `sign_in.rs` | its automatic sign-in is there. It is deleted last, so that an undoing cut short is taken up again |
| `services.rs` | its key says that it switched the service on. For Caddy: `CADDY_WAS_ACTIVE=inactive`, and no site put aside |
| the certificate | it was a console (`KIOSK_SESSION`) and the certificate is trusted |

Once a PC is an application, `former.rs` empties the keys that were acted upon: what the owner switches on afterwards is the owner's.

## Differences with the Python edition

None shows in a recording, so none is in `contract/differences.d/`.

| Before | Now | Test |
|---|---|---|
| the program folder and the scripts root ran were the player's | root's, copied, checked up to `/` | `root_programs.rs`, `pc.rs` |
| `install <packages>` as root for any name | ids of the catalogue only | `helper/src/main.rs` |
| everybody could read the light and battery of a DualShock 4 (0666) | the group `input` | `input.rs` |
| the SDDM settings in `/etc/sddm.conf` were not looked at | they win, so they are read and named | `session/autologin.rs` |
| `pacman -Sy` of single packages | the whole system with them | `packages.rs` |
| the whole of `nsswitch.conf` put back at uninstall | only our two words leave | `network_name.rs` |

## Tried and not tried

`setup/src/linux/testing.rs` gives a PC in a folder: files are real, programs answer what the test says. `whole_pc.rs` runs every step through the engine on such a PC: install, change of mode, uninstall, also over a Python install. Put there what depends on the order of the steps.

In the machine GameCore-Manjaro (Plasma, btrfs, 2026-12-24), with a development release:

| Tried | Seen |
|---|---|
| dry run | lists every change, changes nothing |
| install, restart | the home screen without a hand |
| interface, server, window manager, session killed | all back within 20 s |
| desktop once, restart | Plasma, then GameCore again |
| application: open, open twice, close | server and Caddy live with it |
| update as an application, return on the console | the interface comes back by itself |
| power cut between two renames | the guard gives the old version back, whole |
| archive with a byte more, link to `/etc/shadow` in its place | refused |
| uninstall with `--remove-packages`, restart | the sign-in screen of before |

After an uninstall there stay: `/userdata`, the packages something else needs now, the graphics driver, Caddy's own `/var/lib/caddy`, and an empty `/var/lib/gamecore/setup.lock` (the lock is held until the program ends).

Not tried: a real NVIDIA, AMD or Intel card, KWin for X11 (Manjaro does not offer it any more), real sleep and waking by a pad, a PC that a Python edition installed (only its files, in the tests), the emulators, the password and the addons, whose code was not in the trial's release.
