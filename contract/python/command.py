"""One invented Linux command (`nmcli`, `wpctl`, ...). `record.mjs` puts it on the PATH under each name.

It answers what `fake-commands/<name>.json` says for these arguments and does nothing else.
An entry is `{"args": [...], "out": "...", "err": "...", "code": 0}`; an argument `*` matches any,
a last `**` matches the rest. Without an entry: exit code 1.
"""
import json
import sys
from pathlib import Path


def matches(wanted: list[str], given: list[str]) -> bool:
    if wanted and wanted[-1] == "**":
        given, wanted = given[:len(wanted) - 1], wanted[:-1]
    return len(wanted) == len(given) and all(w in ("*", g) for w, g in zip(wanted, given))


def main(name: str, given: list[str]) -> int:
    file = Path(__file__).resolve().parent.parent / "fake-commands" / f"{name}.json"
    entries = json.loads(file.read_text(encoding="utf-8")) if file.is_file() else []
    for entry in entries:
        if matches(entry["args"], given):
            sys.stdout.write(entry.get("out", ""))
            sys.stderr.write(entry.get("err", ""))
            return entry.get("code", 0)
    sys.stderr.write(f"{name}: not on the invented PC: {' '.join(given)}\n")
    return 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1], sys.argv[2:]))
