# Addons

`backend/src/addons/`. An addon is a program of its own on `127.0.0.1:8770-8799`, with a page for phones that Caddy opens after the password. `gamecore-setup addon` installs, updates and removes them; the server starts that command, tells the interface how it goes, and reads the list it writes.

| Route | Does |
|---|---|
| `GET /api/addons`, `GET /gc/addons` | the installed ones, by name. The second is the one phones reach |
| `GET /api/addons/available` | the answer of `gamecore-setup addon list --json`, 60 s at most |
| `POST /api/addons/{name}/install`, `/update`, `DELETE /api/addons/{name}` | answer at once; then `addon:log` for each line and `addon:done`, always |
| `POST /api/addons/notify` | an addon speaks to the interface: `{"event": "rom_uploaded", "data": {...}}` |

`config/addons.json` is written by the command only. Broken or absent, it is an empty list.

## What is surprising

- One operation at a time. The question and the reservation are one step: two requests of the same instant once both found it free.
- The limit of 600 s is for reading and waiting together. A script that hangs keeps its output open, and a limit on its end alone never fires.
- At the limit the command is ended. A hook it started is not its server's child: the command must have a shorter limit of its own.
- A command that says thousands of lines is held back. `/ws` closes a client that is 256 events behind, so after each 64 lines the server waits, three seconds at most, until every screen has taken them. Meanwhile 64 more lines may wait, then the pipe fills and the command waits too. A line above 8 KiB comes in pieces.
- After the end of the command its last words are read until half a second of silence, five seconds at most: a program it left behind may hold the pipe, silent or not.
- **An event name with `:` is refused.** Those are GameCore's: an addon could say `game:finished` over a running game, and the Python editions let it.
- `addon:done` is sent after the place is free, so that whoever hears it may ask for the next one.
