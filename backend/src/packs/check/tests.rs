use serde_json::json;
use tempfile::TempDir;

use super::{super::testing::catalog, *};

type Files<'a> = &'a [(&'a str, &'a str)];

/// A folder of packs. Each is right but for what a test changes.
struct Packs(TempDir);

impl Packs {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn add(&self, name: &str, more: Value, extra: Files<'_>) {
        let mut pack = json!({"id": name, "kind": "emulator", "label": name, "platform": "X", "color": "#00439c",
            "roms": {"extensions": ["*.a", "*.b"]}, "perGame": {"supported": false, "why": "Nobody tried."},
            "linux": {
                "install": {"provider": "flatpak", "appIds": [format!("org.example.{name}")]},
                "launch": {"path": "flatpak", "args": "run @APPID@ -f"},
                "config": {"dest": format!("@FLATPAK_CONFIG@/{name}")}},
            "windows": {
                "install": {"provider": "github", "repo": "a/b", "asset": "x-win64.zip", "version": "latest",
                    "dir": name, "entry": "x.exe"},
                "launch": {"path": format!("@EMULATORS@/{name}/x.exe")},
                "config": {"dest": format!("@EMULATORS@/{name}")}}});
        change(&mut pack, more);
        let folder = self.0.path().join(name);
        for (file, text) in [("pack.json", pack.to_string().as_str()), ("logo.png", "")].iter().chain(extra) {
            let path = folder.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
    }

    fn problems(&self) -> Vec<String> {
        check(self.0.path()).unwrap().1
    }
}

/// Objects are merged; `null` takes a field out.
fn change(below: &mut Value, above: Value) {
    match (below, above) {
        (Value::Object(below), Value::Object(above)) => {
            for (key, value) in above {
                if value.is_null() {
                    below.remove(&key);
                } else {
                    change(below.entry(key).or_insert(Value::Null), value);
                }
            }
        }
        (below, above) => *below = above,
    }
}

// The two seeds of the present editions whose pattern looked ahead: RPCS3's and Azahar's on Windows.
#[test]
fn a_pattern_may_say_what_is_right_after_it() {
    let problems = |pattern: Value, seed: &str| {
        let packs = Packs::new();
        let pads = json!({"maxPlayers": 1, "strategy": "none", "seedMustNotContain": [pattern]});
        packs.add("x", json!({"controllers": pads}), &[("seed/a.ini", seed)]);
        packs.problems()
    };
    let rpcs3 = json!({"pattern": r"^\s*Device:\s*", "unlessFollowedBy": ["\"\"", "\"Null\""]});
    let right = "Player 1:\n  Device: \"\"\nPlayer 2:\n  Device: \"Null\"\n";
    assert_eq!(problems(rpcs3.clone(), right), Vec::<String>::new());
    let wrong = problems(rpcs3, &format!("{right}Player 3:\n  Device: PS4 Controller 1\n"));
    assert!(wrong[0].contains("matches seedMustNotContain"), "one after two that are right: {wrong:?}");

    let azahar = json!({"pattern": "engine[:$]0?sdl", "unlessFollowedBy": [",maptype:all"]});
    assert_eq!(problems(azahar.clone(), "a=\"engine:sdl,maptype:all\""), Vec::<String>::new());
    assert!(!problems(azahar, "a=\"engine:sdl,port:0\"").is_empty());
    assert!(!problems(json!({"pattern": "a"}), "").is_empty(), "a pattern alone is a text");
}

// spec 07 R7, R11
#[test]
fn the_packs_of_this_repository_are_right() {
    let (count, problems) = check(&catalog()).unwrap();
    assert_eq!(problems, Vec::<String>::new());
    assert!(count >= 2);
}

#[test]
fn the_pack_the_tests_start_from_is_right() {
    let packs = Packs::new();
    packs.add("x", json!({}), &[("seed/linux/a.ini", "a = @HOME@/x"), ("seed/b.ini", "BIOS = true")]);
    packs.add("y", json!({}), &[]);
    assert_eq!(packs.problems(), Vec::<String>::new());
}

/// One fault each, and what is said of it.
// spec 07 R7
#[test]
fn each_fault_of_a_pack_is_told() {
    let cases: Vec<(Value, Files<'_>, &str)> = vec![
        (json!({"id": "other"}), &[], "x: it calls itself other"),
        (json!({"colour": "red"}), &[], "unknown field `colour`"),
        (json!({"color": "red"}), &[], "color: not #rrggbb"),
        (json!({"controllers": {"maxPlayers": 1, "strategy": "magic"}}), &[], "unknown variant `magic`"),
        (
            json!({"roms": {"consoles": [{"id": "a", "label": "A", "extensions": ["*.a"]},
                {"id": "c", "label": "C", "extensions": ["*.c"]}]}}),
            &[],
            "c: *.c is not in roms.extensions",
        ),
        (
            json!({"roms": {"consoles": [{"id": "a", "label": "A", "extensions": ["*.a"]},
                {"id": "b", "label": "B", "extensions": ["*.A"]}]}}),
            &[],
            "*.a is claimed by two consoles",
        ),
        (
            json!({"linux": {"bios": {"dir": "@FLATPAK_CONFIG@/x/bios"}}}),
            &[],
            "bios: one of files and anyFile [linux]",
        ),
        (
            json!({"linux": {"bios": {"dir": "@FLATPAK_CONFIG@/x", "files": [{"file": "../a.bin", "note": "n", "required": true}]}}}),
            &[],
            "a file outside bios.dir [linux]",
        ),
        (
            json!({"linux": {"postInstall": [{"run": "steps/x.sh"}]}}),
            &[],
            "postInstall: nothing does it any more",
        ),
        (json!({"linux": {"hostAccess": {"ptrace": true}}}), &[], "hostAccess.ptrace: nothing does it"),
        (json!({"supersededBy": ["nobody"]}), &[], "supersededBy: not the name of a current pack"),
        (json!({"sharesEmulator": "nobody"}), &[], "sharesEmulator: not the name of a pack"),
        (
            json!({"linux": {"install": {"provider": "pacman", "packages": ["x"], "appIds": null}}}),
            &[],
            "a Flatpak token without install.appIds [linux]",
        ),
        (
            json!({"linux": {"launch": {"args": "run org.example.x -f"}}}),
            &[],
            "an application id instead of @APPID@ [linux]",
        ),
        (
            json!({"linux": {"launch": {"preferIfPresent": {"path": "x", "args": "run org.example.x"}}}}),
            &[],
            "an application id instead of @APPID@ [linux]",
        ),
        (
            json!({"windows": {"install": {"asset": "x-linux.zip"}}}),
            &[],
            "does not name a build for Windows [windows]",
        ),
        (
            json!({"windows": {"config": {"dest": "@EMULATORS@/other"}}}),
            &[],
            "are in the emulator's folder [windows]",
        ),
        (
            json!({"windows": {"launch": {"path": "@EMULATORS@/x/other.exe"}}}),
            &[],
            "launch.path: not the program install brings [windows]",
        ),
        (
            json!({"windows": {"launch": {"args": "--dir @GAMECORE_DATA@/x"}}}),
            &[],
            "a folder goes between double quotes",
        ),
        (
            json!({"windows": {"launch": {"args": "--dir \"C:\\Games\""}}}),
            &[],
            r"C:\ means nothing on Windows [windows]",
        ),
        (
            json!({"windows": {"install": {"provider": "retroarch", "core": "mesen", "repo": null, "asset": null,
                "version": null, "dir": null, "entry": null},
                "launch": {"kind": "retroarch", "path": null, "config": "x.cfg",
                    "core": "@EMULATORS@/retroarch/cores/fceumm_libretro.dll"},
                "config": {"dest": "@EMULATORS@/retroarch/gamecore"}}}),
            &[],
            "launch.core: not the one install.core brings [windows]",
        ),
        (
            json!({"linux": {"config": null}}),
            &[("seed/linux/a.ini", "a")],
            "seed: without config.dest [linux]",
        ),
        (
            json!({}),
            &[("seed/a.ini", "a = 030000004c050000cc09000000006800")],
            "seed/a.ini: 030000004c050000cc09000000006800 is the GUID of a pad",
        ),
        (
            json!({}),
            &[("seed/a.ini", "left:axis$00$1guid$003008fe54c050000cc09000000006800$1port")],
            "03008fe54c050000cc09000000006800 is the GUID of a pad",
        ),
        (json!({}), &[("seed/linux/a.ini", "a = /home/somebody/x")], "/home/somebody/ is somebody's folder"),
        (json!({}), &[("seed/windows/a.ini", "a = @HOME@/x")], "seed/a.ini: @HOME@ means nothing on Windows"),
        (
            json!({"controllers": {"maxPlayers": 1, "strategy": "none", "seedMustNotContain": ["^Device ="]}}),
            &[("seed/a.ini", "[Pad]\nDevice = x")],
            "seed/a.ini: \"Device =\" matches seedMustNotContain",
        ),
        (
            json!({"controllers": {"maxPlayers": 1, "strategy": "none", "seedMustNotContain": ["a(?!b)"]}}),
            &[],
            "controllers.seedMustNotContain: regex",
        ),
        (json!({}), &[("seed/a.ini", "BIOS = scph1001.bin\n")], "scph1001.bin is not in bios.files"),
    ];
    for (more, files, expected) in cases {
        let packs = Packs::new();
        packs.add("x", more.clone(), files);
        let problems = packs.problems();
        assert!(
            problems.iter().any(|problem| problem.contains(expected)),
            "{more}: {expected}: {problems:?}"
        );
        assert!(problems.iter().all(|problem| problem.starts_with("x: ")), "{problems:?}");
    }
    let packs = Packs::new();
    packs.add("x", json!({}), &[("seed/a.ini", "a = 0123456789abcdef0123456789abcdef")]);
    assert_eq!(packs.problems(), Vec::<String>::new(), "any 32 digits are not a pad");
    fs::remove_file(packs.0.path().join("x/logo.png")).unwrap();
    assert_eq!(packs.problems(), ["x: no logo.png or logo.svg"]);
    fs::write(packs.0.path().join("x/pack.json"), "{").unwrap();
    assert_eq!(packs.problems().len(), 1);
}

// spec 07 R11
#[test]
fn what_two_packs_share_has_one_owner() {
    let packs = Packs::new();
    packs.add("x", json!({}), &[]);
    packs.add(
        "y",
        json!({"roms": {"dir": "emu/x"}, "linux": {"install": {"appIds": ["org.example.x"]}},
        "windows": {"install": {"dir": "x", "asset": "y-win.zip"}, "launch": {"path": "@EMULATORS@/x/x.exe"},
            "config": {"dest": "@EMULATORS@/x"}}}),
        &[],
    );
    assert_eq!(
        packs.problems(),
        [
            "y: install.appIds: org.example.x is x's [linux]",
            "y: install.dir: x is x's, installed otherwise [windows]",
            "y: roms.dir: emu/x is x's",
        ]
    );

    // The same emulator for two consoles, said and done right.
    let shares = json!({"sharesEmulator": "x",
        "linux": {"install": {"appIds": ["org.example.x"]}, "config": null},
        "windows": {"install": {"dir": "x"}, "launch": {"path": "@EMULATORS@/x/x.exe"}, "config": null}});
    let packs = Packs::new();
    packs.add("x", json!({}), &[]);
    packs.add("y", shares.clone(), &[]);
    assert_eq!(packs.problems(), Vec::<String>::new());
    for (more, files, expected) in [
        (json!({"linux": {"launch": {"args": "run @APPID@ -g"}}}), &[][..], "install or launch is not"),
        (json!({"controllers": {"maxPlayers": 1, "strategy": "none"}}), &[], "are the owner's"),
        (json!({}), &[("seed/a.ini", "a")], "seed is the owner's"),
    ] {
        let mut wrong = shares.clone();
        change(&mut wrong, more);
        let packs = Packs::new();
        packs.add("x", json!({}), &[]);
        packs.add("y", wrong, files);
        assert!(packs.problems().iter().any(|problem| problem.contains(expected)), "{expected}");
    }
}

#[test]
fn a_folder_without_packs_is_not_ok() {
    let empty = tempfile::tempdir().unwrap();
    assert_eq!(check(empty.path()).unwrap(), (0, Vec::new()));
    assert!(check(&empty.path().join("nowhere")).is_err());
}
