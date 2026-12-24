# The budgets of architecture section 18

Measured on 2026-12-24 on a developer's PC, **not in a VM**: release build with the invented PC (`fake`), so no sound, screen, pad or real emulator is behind a figure. Other builds ran at the same time: the highest figures show it. These are not rows of the comparison between editions ([README.md](README.md)). Every run: [2026-12-24-budgets-linux-server.json](2026-12-24-budgets-linux-server.json).

Server, 5 runs, folder of 2000 more games:

| Budget | Target | Median | Lowest | Highest |
|---|---|---|---|---|
| Start to `/api/ready` (files already read once by the system) | 300 ms | 8.2 ms | 7.2 | 16.4 |
| `/api/systems`, warm | 5 ms | 0.35 ms | 0.30 | 4.8 |
| The 2000 games of one console, warm | 20 ms | 1.3 ms | 1.3 | 1.9 |
| Memory at rest | 40 MB | 28.3 MiB | 27.7 | 34.9 |
| Processor at rest | 0.5 % of a core | 0.03 % | 0 | 0.03 |
| Launch to process started: a script in the place of the emulator, no pad, small library | 150 ms | 10.2 ms | 8.3 | 32.2 |

`/api/systems` and the games are the median of 300 requests in each run.

Interface, exact, from the build and its tests:

| Budget | Target | Now |
|---|---|---|
| First script of the interface | 300 KB | 293.2 KB |
| Pages `cover` and `overlay` | 10 KB each | 4.4 and 3.5 KB |
| Requests of the first home screen | 6 | 6 at most, held by `homeRequests.test.tsx` |
| Rows for 2000 games | 60 | under 60, held by `GameList.test.tsx` |

- Six is for the home screen and its bar. The whole interface, with what its frame and its theme ask, sends 15 requests at the first screen, and 21 to 34 with the other themes.
- The first script has 7 KB left: the next thing a screen needs goes in `components/later.tsx`.

Not measured:

- Server killed to interface connected, 2 s. On Linux it follows from the parts: systemd waits 1 s, the page tries again every 0.5 s, the start is above. On Windows the installer's supervisor decides.
- Memory and processor behind a real game, `nes` with pads set, and all of this in a VM or on Windows.
