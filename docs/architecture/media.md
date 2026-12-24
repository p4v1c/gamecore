# Media

Covers, pictures, clips and texts of the games. Code: `backend/src/media/`.

| Part | File | What it decides |
|---|---|---|
| game | `game.rs` | where the files of a game are, and that a name never leaves its folder |
| cover | `covers.rs`, `encode.rs` | the one flat picture of a game, and its lossless WebP |
| manifest | `scrape.rs`, `manifest.rs` | everything the sources have for a game, in `emu/gamemedia/<system>/<game>/game.json` |
| files | `files.rs`, `content.rs` | one picture, clip or paper, fetched the day something asks |
| text | `texts.rs` | what `GET /metadata` answers |
| sources | `sources/` | one file or folder for each server |
| names | `matching/` | whether two titles are the same game |
| ahead | `prefetch.rs`, `clips.rs`, `index_worker.rs` | what is fetched before anyone looks |
| internet | `web.rs` | the only place that reaches it. On a fake PC it never does |

## Looking for a cover

The first that answers wins: the file on the disk, the flat folder of the first versions, a `.miss` younger than a week, the picture inside the game (`library::icon`), the Steam store (PC games), the manifest, the serial of the disc, libretro, TheGamesDB. A file the player drops in `emu/covers/<system>/` therefore wins for good.

`GET /covers?refresh=true` asks the sources again. The picture that is there is replaced only once another one is on the disk.

## None, or could not ask

| What happened | What is written |
|---|---|
| every source that was asked said no | `.miss`, or `found: false`, with `tiers_tried`: who said it |
| one could not be asked: no network, 403, 429, 5xx, quota | nothing |
| a source has no key, or the index is not built | it is not asked, and not in `tiers_tried`: the day it comes, the game is looked for again |

`tiers_tried` holds `screenscraper`, `launchbox`, `names` (libretro) and `thegamesdb`. The `gamemedia` of older files stands for the first two.

## ScreenScraper

The developer id is the same for every GameCore in the world, and it is what gets banned.

- One request at a time, 1.2 s apart, questions and files together. A test times it.
- 429 and "maximum threads" wait, three tries. Quota used up or sign-in refused: no request for an hour, and nobody waits for its turn meanwhile. A 403 for one file is about that file only.
- The addresses of a manifest are written without the keys. They are put back at the download, for `https` and `screenscraper.fr` only.
- Files above 384 MiB get no digest. `GAMEMEDIA_HASH_MAX`, which changed that in the present editions, is not read any more: no installer set it.
- A digest is a proof only when the answer gives it back; otherwise the title is compared too.
- A flat plate stands for "none": the file is asked from LaunchBox, or the entry becomes `blank`.

## Names

`matching::normalize` and `ratio` give the same results as Python's: the index on the players' disks holds names written by them. `matching/tests.rs` has the recorded answers. Do not improve them alone: raise the version of the index with them.

Compared on 2026-12-24 with the Python edition over the dump of that day: the 194 225 names, 60 000 scores and 1479 searches gave the same answers, and the two indexes hold the same rows, but for the blanks around 1499 names, which are left out here.

A title without one Latin letter normalises to nothing. Its own letters are compared then, and only a near equality is taken.

Folder of a game: the name without its suffix, in lower-case ASCII. After `.zip`, `.7z` and `.rar` a second one goes too when it looks like one: `game.nds.zip`, but not `Dr. Mario.zip`. The present editions always removed two, so that `Super Mario Bros`, `Super Mario Bros. 2` and `3` shared one folder. Such a folder goes to the game its manifest names, the first time any of them is looked at (`Game::known_folder`); the others are looked for again.

## Locks and threads

One lock for each game: the second question waits and reads what the first found. Two games have no lock in common but the turn at ScreenScraper, which one request keeps until its answer or its file is there: an account may only have one at a time. Searches and downloads run in `Slow::Downloads`, which has two places: while a long clip comes from ScreenScraper and another game waits for its turn there, the covers of the other sources wait too. Encoding runs in `Slow::Pictures`, one at a time: a large cover takes 64 MB.

## When nobody plays

| Task | Starts after | What it does |
|---|---|---|
| pictures ahead | 15 s | covers and texts of the new games of every console, three at a time; then the slugs of `GAMECORE_WARM_MEDIA`; once, the PNG covers left by older versions |
| media index | 60 s | builds the LaunchBox index if it is missing, then looks at every game again. `GAMECORE_MEDIA_INDEX=0` stops it |
| clips | 180 s, then every 3 h | keeps the clips of the most played games within `GAMECORE_STANDBY_VIDEO_CAP_GB` |

Each looks at the screen before each game or file, and waits while a game or Discord has it. The index is not refreshed after its first build: `gamecore build-media-index --refresh` does it.

## The encoder

Measured on 2026-12-24 on 200 covers of libretro (four consoles), against Pillow 12.2:

| | Pillow | `webp` crate |
|---|---|---|
| 78.4 MB of PNG become | 56.9 MB | 56.9 MB |
| pictures whose dots or colour profile changed | | 0 of 191 |
| PNG kept because it was smaller | 9 | the same 9 |

The largest file took 2.9 s. The crate writes no colour profile: `encode.rs` puts it in the container. A picture with 16 bits a colour, or one that moves, stays a PNG.

## Tests

`testing.rs` gives a console with a pretended internet: `tell` says what each address answers, `asked` gives the addresses. `launchbox/python-index.gz.hex` is an index made by the Python edition.
