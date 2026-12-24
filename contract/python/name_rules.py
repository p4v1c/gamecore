"""Python's answers for the rules on names: `name_rules.py <code of a present edition> > name-rules/<system>.json`.

The Rust server ports these rules from Python's `re`, `pathlib`, `unicodedata` and `difflib`;
their corners are not written anywhere, so the answers themselves are the specification.
"""
import difflib
import json
import sys
from pathlib import Path

NAMES = [
    "Meadow Quest (USA).nes", "Meadow Quest 2 - The Return (Europe) (Rev 1).nes", "UPPER.NES", ".hidden", "no extension",
    "", ".", "..", "a.b.c.d", "game.nds.zip", "game.zip.nds", "game.tar.gz", "game.7z", "Game v1.2.iso", "Game.lutris",
    "Game.toolongsuffix", "Ends with dot.", "  spaces  .nes", "fifa-19.iso", "one_two-three.sfc", "Two__Words Here.sfc",
    "Final Fantasy VII (USA) (Disc 1).cue", "Final Fantasy VII (USA) (Disk 2) [!].bin", "Game (CD3).iso",
    "Legend of Zelda, The - Twilight Princess (USA).iso", "Bug's Life, A (Europe) (En,Fr,De).bin",
    "Pokémon - Édition Rouge (France) (SGB Enhanced).gb", "ポケットモンスター 赤 (Japan).gb", "Straße (Germany).nes",
    "Ｆｕｌｌ Ｗｉｄｔｈ (Japan).nes", "I\u0307stanbul (Turkey).nes", "½ Life ² (USA).url", "Sonic & Knuckles + Sonic 3.md",
    "Game (USA, Europe) (v1.1) (Proto) [b1].z64", "Game (En+Fr).nes", "Game (Rev A).nes", "Game (1998)(Someone)(PAL).adf",
    "Unclosed (USA.nes", "Closed) only.nes", "Nested (one (two)).nes", "[0100216014472000] Something [v0][US].nsp",
    "FIFA 22 Nintendo Switch Legacy Edition [0100216014472000][v0][US].nsp", "Nintendo Switch.nsp", "Mario Kart Wii (USA).wbfs",
    "Nintendo Switch Sports.nsp", "Half-Life 2 - steam.url", "Half-Life 2 - gog.url", "Half-Life 2 - Steam.url", "007 - Agent.iso",
    "Rocky 007 vs 08.iso", "Street Fighter II' Turbo.sfc", "Rock'n Roll Racing.sfc", "Rock\u2019n Roll Racing.sfc",
    "The The.nes", "An.nes", "Another World.sfc", "A.nes", "Therapy.nes", "BLUS12345-Demo Name", "DEMO00001-Meadow Tales",
    "folder/inside.nes", "back\\slash.nes", "tab\there.nes", "new\nline.nes", "Dash — Long.nes", "e\u0301 decomposed.nes",
    "Ⅻ Roman (USA).nes", "Final Fantasy XIII-2.iso", "٣ Arabic Digit.nes", "Mega Man X4 (USA).chd", "1943 - The Battle of Midway.nes",
]
LONG = "meadowquest" * 25
PAIRS = [
    ("", ""), ("a", ""), ("abc", "abc"), ("abcd", "bcde"), ("meadowquest", "meadowquest2"), ("tide", "diet"), ("diet", "tide"),
    ("finalfantasyvii", "finalfantasyviii"), ("zeldatwilightprincess", "legendofzeldatwilightprincess"), ("abab", "baba"),
    ("streetfighteriiturbo", "superstreetfighterii"), ("ポケット", "ポケモン"), ("qabxcd", "abycdf"),
    # From 200 letters on, difflib leaves out the letters that come often: the answer is not the plain one.
    (LONG[:199], LONG[5:204]), (LONG[:200], LONG[5:205]), (LONG, LONG[7:] + "xyz"), ("short", LONG),
]


def answers(root: str) -> dict:
    sys.path.insert(0, root)
    from backend.services import gameid, rom_scanner
    from backend.services.gamemedia import helpers, parser, search

    rules = {
        "parse": parser.parse_rom, "normalize": parser.normalize, "without_platform": parser.without_platform,
        "numbers": search.numbers_of, "display_name": rom_scanner.clean_name, "id_from_name": gameid.from_filename,
        "refused_as_a_game": helpers.looks_like_game, "media_key": helpers.game_key,
        "stem": lambda name: Path(name).stem, "suffix": lambda name: Path(name).suffix,
        "cover_name": lambda name: Path(Path(name).stem).stem,
    }
    return {
        "names": [{"name": name, **{rule: answer(name) for rule, answer in rules.items()}} for name in NAMES],
        "ratios": [{"a": a, "b": b, "ratio": difflib.SequenceMatcher(None, a, b).ratio()} for a, b in PAIRS],
    }


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8", newline="\n")
    print(json.dumps(answers(sys.argv[1]), indent=1, ensure_ascii=False))
