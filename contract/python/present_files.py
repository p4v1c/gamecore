"""Make `sandbox/present/`: the files that only the present edition can make. Run once with its Python.

    present_files.py <code root of the present edition> <out folder>

The password is `sandbox-password`; the secret is the text below. Neither protects anything.
"""
import asyncio
import json
import os
import sqlite3
import sys
import tempfile
from pathlib import Path

SECRET = b"sandbox secret, protects nothing"
PLAYED = [
    ("Meadow Quest (USA).nes", "nes", 3661, 4, "2025-05-06T07:08:09.123456+00:00"),
    ("Pixel Harbour (Japan).nes", "nes", 59, 1, "2025-04-01T00:00:00+00:00"),
    ("Comet Run (USA).cue", "olddisc", 100, 1, "2025-01-01T10:00:00.000001+00:00"),
    ("Comet Run (USA) (Track 1).bin", "olddisc", 7200, 9, "2025-03-01T10:00:00.500000+00:00"),
    ("Same Name.iso", "olddisc", 10, 1, "2025-02-01T10:00:00.500000+00:00"),
    ("Same Name.iso", "ppsspp", 20, 2, "2025-02-02T10:00:00.500000+00:00"),
    ("demoapp", "demoapp", 500, 5, "2025-06-01T10:00:00.500000+00:00"),
]
OTHER_PROFILE = [("Meadow Quest (USA).nes", "nes", 42, 1, "2025-07-01T10:00:00.500000+00:00")]
COLUMNS = "game_key, system_id, total_secs, session_count, last_played"


def main(root: str, out: Path) -> None:
    data = Path(tempfile.mkdtemp())
    (data / "config").mkdir()
    os.environ.update(GAMECORE_PATH=root, GAMECORE_DATA=str(data))
    sys.path.insert(0, root)
    from backend.db import get_db, init_db
    from backend.services import auth

    async def make_tables() -> None:
        await init_db()
        await (await get_db()).close()      # its thread would keep this program alive

    asyncio.run(make_tables())
    out.mkdir(parents=True, exist_ok=True)
    with sqlite3.connect(data / "config/playtime.db") as db:
        db.executemany(f"INSERT INTO playtime ({COLUMNS}) VALUES (?, ?, ?, ?, ?)", PLAYED)
        db.executemany(f"INSERT INTO profile_playtime (profile_id, {COLUMNS}) VALUES ('00000000000000b2', ?, ?, ?, ?, ?)", OTHER_PROFILE)
        db.commit()
        db.execute("VACUUM")
    db.close()
    (out / "playtime.db").write_bytes((data / "config/playtime.db").read_bytes())
    (out / "auth_secret").write_bytes(SECRET)
    (out / "auth.json").write_text(json.dumps({"hash": auth._ph.hash("sandbox-password"), "generation": 3}) + "\n")

    old = out.parent / "old" / "playtime-by-file-only.db"      # before two consoles could hold the same name
    old.parent.mkdir(exist_ok=True)
    old.unlink(missing_ok=True)
    with sqlite3.connect(old) as db:
        db.execute("CREATE TABLE playtime (game_key TEXT PRIMARY KEY, system_id TEXT NOT NULL, "
                   "total_secs INTEGER NOT NULL DEFAULT 0, session_count INTEGER NOT NULL DEFAULT 0, last_played TEXT)")
        db.executemany(f"INSERT INTO playtime ({COLUMNS}) VALUES (?, ?, ?, ?, ?)", PLAYED[:4])
    db.close()


if __name__ == "__main__":
    main(sys.argv[1], Path(sys.argv[2]))
