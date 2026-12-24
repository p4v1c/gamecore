# Installer and session on Windows

Code: `setup/src/windows/`. What is the same on both systems is in [setup.md](setup.md), the update in [update.md](update.md).

| File | What it does |
|---|---|
| `mod.rs` | Windows as the engine sees it (`SystemSetup`) |
| `steps.rs`, `steps/` | what an install changes, one file for each step, in the order of `steps::all` |
| `session.rs`, `session/` | the program `gamecore-session` |
| `curtain.rs` | black over the screens between the sign-in and the interface, and at the end of a session |
| `update.rs`, `running.rs`, `addon_tasks.rs` | stop and start everything, the guard, the notice, the second half of an update |
| `unpack.rs` | `GameCore-Setup.exe`: `gamecore-setup.exe` with the release behind it |
| `python.rs` | the Python the addons need, fetched with the first of them |
| `win32/` | every raw call of Windows, behind functions without `unsafe`. Nothing here knows GameCore |

No PowerShell, neither to install nor to update.

## `gamecore-session`

| Argument | Started by | Rights |
|---|---|---|
| none, `run` | the task `\GameCore\Session`, and the shortcut | the task: all. The shortcut: the player's, and it starts the task or wakes the copy that runs |
| `shell` | Winlogon, in the place of Explorer | the player's |
| `desktop` | the owner, by hand | all; without them it opens a window of folders |
| `curtain`, `curtain-draw` | the service `GameCoreCurtain`, and itself on each desktop of Windows | SYSTEM |
| `finish-ssh` | a task of the start-up, when Windows puts OpenSSH in place at the next restart only | SYSTEM |
| `guard` | the task `\GameCore\FinishUpdate`, at the start of a PC that was switched off in an update | SYSTEM |
| `uninstall`, `uninstall-now` | the settings of Windows; then itself, once the question was answered | the player's, then all |

The supervisor starts the server with every right and the interface with those of the player. The interface shows pages of the internet: it gets no key of an account in its environment, and its rights come from the shell of this sign-in.

| What ends | What follows |
|---|---|
| the interface, code 0 | the player left: the desktop of a console, the end of an application |
| the interface, another code; the server, any code | a start at once the first time, after 5 s for the next ones, after 60 s from the fifth crash in two minutes. Never given up |
| the server runs and `/api/ready` fails three times, 10 s apart | the server alone is ended and started again; games live in their own jobs, and it takes them back |

Three minutes are left to a server that has never answered: it may be bringing a database up to date. A sleep of the PC is no silence.

## The shell of a console

`Winlogon\Shell` names `gamecore-session shell`. Explorer is the desktop only when that value names it **while it starts**, so a trip to the desktop points it at Explorer for that time and puts ours back, whatever happens. Every start of the session puts it back too, but only when the record says that GameCore is the shell of this PC. When Explorer shows no taskbar, Task Manager opens: a player never faces a black screen without a way out. A sign-out ends the interface like a player who leaves: `screen::is_ending` tells them apart.

The way back is the shortcut, or the pad: the server still hears it, and Guide twice (or Start+Select held) starts `gamecore-session`, which wakes the one that runs. On Linux the desktop is another session and GameCore's is over: a restart of the PC leads back.

`Shell` set by another program is left alone, and an uninstall always leaves one that exists.

Windows deletes no program that runs. An uninstall typed from `bin/` first gives its own file another name beside the program folder, which goes at the next start of the PC.

## After a power cut in an update

[update.md](update.md) says what the repair does. On Windows nothing can be ordered before the sign-in, which starts GameCore from the very folder that has to move, and Windows moves no folder a program runs from. So the task runs a copy of `gamecore-session` kept in the state folder: it stops GameCore, runs `gamecore-setup guard`, does both again when a sign-in came in between (three times at most), and starts what a console needs. An application stays closed.

## Over the Python edition

Its tasks, `Winlogon\Shell` and its Caddy name files that the copy takes away. Two rules keep a console that starts, whatever fails:

- a step that makes something start GameCore first asks whether that program is there (`steps::need`). After a copy that failed, or that a power cut undid, what starts the Python edition stays as it is;
- `start-new-version` comes right after the copy, before the downloads and before the password that may be refused, and points at the new version what started the one before.

`gamecore-setup rollback` does not go back to a Python version: nothing would start it any more.

## Automatic sign-in and curtain

The password is an LSA secret and never a value of the registry. Windows signs in alone; where a person has to type a password there is no curtain, or nobody would see the question. The curtain lifts when the interface is shown, when somebody touches a key, and after its limit.

## Rights

| Folder | Who |
|---|---|
| program folder, state folder | administrators write. `session.env` and `setup.lock` are not even read by others |
| data folder | the player and administrators. Other accounts lose it, and get it back at the uninstall |

What an install runs with every right is downloaded and unpacked in the state folder, never in the temporary folder of an account, and its SHA-512 is compared.

A release unpacked by Explorer carries the mark of a download in every file. The step `register-session-task` removes it from the program folder, or SmartScreen would question `GameCore.exe`.

## Defender

`DEFENDER_OFF=1` sets the official policies, and nothing else. Tamper Protection and Smart App Control are locks of their owner: the installer says so, the wizard opens the page of Windows, and a person turns them off or not. Nothing here works around them.

## Try it

The tests of this folder run on Windows only, and change nothing there but `HKCU\Software\GameCoreTest`:

```
cargo test -p setup --features fake windows::
```

Two of them need an administrator: run them there with `-- --ignored`.

`gamecore-setup install --dry-run` prints every change it would make and makes none, without the rights of an administrator.
