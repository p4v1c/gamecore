# Measures

The same script and steps for the four editions: Python and Rust, Linux and Windows. No figure is here until all runs of a row were made that way.

## Conditions

- One VM on at a time, same processors and memory for both editions of a system, nothing else at work on the PC, on mains power.
- No internet: a present edition that finds one downloads its media index at the start, and that would be measured. The VM stays reachable, so refuse it to the server: `PYTHONPATH=<this repository>/contract/python/no_network` for a Python edition.
- On Windows, in the signed-in session: over SSH no game can start. End the installed console first; a VM draws its interface with the processor.
- Same sandbox (`contract/make-sandbox.mjs`), small and large (2000 more games).
- At least 5 runs. The table gives the median, the lowest and the highest; the JSON file keeps every run.
- A file of results is never written over. A VM is not a real PC: compare editions, not absolute values.

## Rows

| Row | Command |
|---|---|
| Start to ready, latency of the routes (median and p95 of 300 requests, one connection), first list of 2000 games, server at rest, launch of a game | `measure.mjs server` |
| Memory and processor at rest of the installed console: server, interface, together | `measure.mjs rest --names python,electron` |
| Sign-in to the home on screen | `measure.mjs pictures`, on the PC that holds the VM; the first picture with the home gives the time, to about 0.3 s |
| Release and installed size | `measure.mjs size` |
| Install, build and test time | `measure.mjs time --before "<undo>" --command "<do>"` |

Memory is the proportional share (PSS) on Linux, where the script must run as the same account or root, and the private working set on Windows. The two are not comparable with each other. Processor is a percentage of one core over 60 s, after 60 s without a request.

The `server` rows need the real command of the edition, for example on Linux:

    node scripts/measure.mjs server --edition python-linux --work /tmp/measure --code /opt/GameCore \
      --command "exec /opt/GameCore/venv/bin/python -m uvicorn backend.main:app --port {port} --log-level warning" --out python-linux-server.json
