# Installer

`gamecore-setup` installs, changes the mode, updates and removes. Code: `setup/`. The update has its own page, [update.md](update.md).

| File | What it does |
|---|---|
| `cli.rs` | the subcommands |
| `settings.rs` | the choices: those of the last install, `install.conf` over them, the command line over both |
| `record.rs` | `install-manifest.json`: the first value of everything the installer replaced |
| `engine.rs` | which steps, in which order, and what a failure means |
| `steps/` | what is the same on both systems |
| `system.rs` | the two traits a system implements |
| `linux/`, `windows/`, `fake/` | the systems, and the PC of the tests |
| `addons.rs` | `gamecore-setup addon` |
| `wizard.rs`, `wizard/` | the questions on the TV |

## Add a step

1. A file in `setup/src/<system>/`, or in `steps/` when both systems do the same, with a type that implements `Step`.
2. One line in `SystemSetup::steps`, at its place: the list is the order.

`apply` writes the value it is about to replace in the record **before** it replaces it, with `Record::note`, which keeps the first one for ever: a second install would otherwise note our own value as the player's. `undo` reads the record and nothing else. `plan` says what `apply` would do and changes nothing; `--dry-run` is that.

| Answer of the step | Means |
|---|---|
| `is_core` | without it GameCore does not start: exit code 1, and nothing takes the desktop's place |
| not core | an extra: a warning, exit code 4 |
| `is_console_only` | undone on a PC where GameCore is an application |
| `replaces_the_desktop` | only after every core step passed |
| `is_undone_last` | the program itself: without it nobody can try the uninstall again |

A name of a step is a key of the record: it never changes once released.

## Records of the Python editions

Both are read: `manifest.env` of Linux (`former.rs`), `install-manifest.json` of Windows (same file, same names). What they noted is undone by the steps of the same name, or by those that ask for `former::STEP`.

## Passwords

From `GAMECORE_SETUP_WEB_PASSWORD` and `GAMECORE_LOGON_PASSWORD`, or for the web password from `install.conf`. A command line that holds one is refused: every account can read it. `command.rs` takes both variables away from whatever we start.

## Lock

`<state>/setup.lock`, held by the operating system for as long as the process lives: install, uninstall, update, return and guard exclude each other, and a dead one blocks nobody.

## Wizard

Pages served on `127.0.0.1`, on a free port, and shown by the shell of the release (`SystemSetup::open_wizard`).

- The address holds a token that is good once and gives a cookie. This program has every right on the PC, and any program or web site can send requests to a local port: `Host`, `Origin` and cookie are checked before every answer.
- The engine runs in the same program. No `install.conf` is written, so no password nor key is ever in a file.
- The pages ask for the state every second. When nobody has asked for 90 s and nothing runs, the wizard ends. An install whose window died goes on to its end; one that the player leaves, after a question, is stopped with what it started.
- A pad is enough: `pad.js` moves between the buttons, `keyboard.js` types, and folders are chosen from a list.
- The list of emulators comes from `gamecore emu list --json` of the release that is shown.
- Only its own folder may hold the release; an installer that came alone downloads one, with the checks of an update.
