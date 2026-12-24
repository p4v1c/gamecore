# Contract

What the two Python editions answered, kept as files. The Rust server must answer the same, or say why not in `differences.d/`.

| File | What it is |
|---|---|
| `requests.json` | Every request, by group. Each group gets a new sandbox and a new server; its requests are sent in order |
| `added.json` | What an answer has more than theirs, by route, with the reason. `differences.d/` is for what is not the same |
| `routes.json` | The routes of the two Python editions, by package |
| `recordings/<system>/<gg><rr>-<name>.json` | Answer, events and changed files of request `rr` of group `gg` |
| `name-rules/<system>.json` | Python's answers for the rules on names |
| `make-sandbox.mjs`, `sandbox/` | An invented player's data. Same bytes each time |
| `fake-pc.json`, `fake-commands/` | One invented PC: pads, screens, disks, networks |
| `record.mjs`, `python/` | The recorder, and what makes a Python server see the invented PC |
| `marks.mjs` | What replaces dates, ports, folders and random ids |
| `check.mjs` | Every route has a recording; nothing of a person is in this folder |

## Read a recording

- `events`: what `/ws` sent, in order, from the request to 250 ms after its answer, or to the event named by `until` in `requests.json`. `gp:controllers` comes at regular times whatever is asked, so it is left out except where it is waited for.
- `files`: what the request changed under the data folder (`~/`: under the home folder). JSON is written out, other files are a sum and a size, `null` is a deleted file. Logs, `playtime.db` and `gamecontrollerdb.txt` are left out: the play time routes show the first, the last is made again from `gamecontrollerdb_user.txt`. In the groups `start`, `profiles-first-start` and `profiles-damaged`, the first request also carries what the start itself changed.
- `save`: takes a value of the answer; a later path or header names it as `{newProfile}`, and answers show it as `<newProfile>`.
- `prepare`: files changed in the sandbox before the start. `pads`: the only pads present in this group. The replay presses A, pushes the stick and unplugs the pad once the mapping websocket has said its first message.
- `compare: "shape"`: only keys and types are fixed, the values depend on the PC or on Python's wording.
- `closed: 1006` on a websocket: the server left without a close frame, or refused before accepting.

Add a group at the end and a request at the end of its group: the numbers are names, and `differences.d/` uses them.

## Record again

Only in a test VM, never on a PC in use: the server starts processes and ends them.

    node contract/record.mjs --root <code of the edition> --python <its python> --work <new folder>
    python contract/python/name_rules.py <code of the edition> > contract/name-rules/<system>.json
    node contract/check.mjs

On Windows, run it in the signed-in session: over SSH no game can start. Recorded from the published editions, Linux 1.3.70 and Windows 0.1.12.

`--root` needs `backend`, `scripts`, `VERSION` and the packs `nes` and `ppsspp`, with `_schema` and `_ota`: the packs present are part of the answers. `sandbox/present` and `sandbox/old` were written by the present code itself (`python/present_files.py`).

## What is invented

The server's own code runs unchanged. Invented, on both systems: the network (every address outside the PC fails), the free disk, the pads and what is pressed in the mapping wizard. On Linux the system's commands (`fake-commands/`), pads' batteries and USB list; on Windows the functions of `backend/services/platform/`. The programs that install, update and list addons are stand-ins (`python/stand-ins/`): the recordings show the routes and events around them, not their work.

So these are not covered here: scraping with a network, a real sleep, an update that is found, real emulator windows, Discord's page.
