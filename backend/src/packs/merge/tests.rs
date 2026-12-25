use serde_json::json;

use super::{
    super::testing::{console, found, id},
    *,
};

fn catalogue(packs: Vec<Value>, system: Os) -> Catalogue {
    let packs = packs.into_iter().map(|pack| found(pack, system));
    packs.map(|found| (found.pack.id.clone(), found)).collect()
}

/// Nothing is removed, `/bin/...` and `flatpak` exist, and every program is installed.
struct Pc {
    packs: Catalogue,
    system: Os,
    kind: PackKind,
    removed: BTreeSet<String>,
    missing: Vec<&'static str>,
    asked: Option<Vec<PackId>>,
}

impl Pc {
    fn on(system: Os, packs: Vec<Value>) -> Self {
        Self {
            packs: catalogue(packs, system),
            system,
            kind: PackKind::Emulator,
            removed: BTreeSet::new(),
            missing: Vec::new(),
            asked: None,
        }
    }

    fn linux(packs: Vec<Value>) -> Self {
        Self::on(Os::Linux, packs)
    }

    fn merge(&self, rows: &[Value]) -> Merged {
        let is_present = |pack: &Pack| !self.missing.contains(&pack.id.as_str());
        let newcomers = match &self.asked {
            Some(asked) => Newcomers::Asked(asked),
            None => Newcomers::Present(&is_present),
        };
        Merge {
            packs: &self.packs,
            kind: self.kind,
            system: self.system,
            removed: &self.removed,
            newcomers: &newcomers,
            expand: &|text| text.replace("@HOME@", "/home/player"),
            is_there: &|path| path.starts_with("/bin/") || path == "flatpak",
        }
        .run(rows)
    }

    /// The row this gives for one row.
    fn row(&self, row: Value) -> Value {
        self.merge(&[row]).rows.swap_remove(0)
    }
}

fn row(id: &str, path: &str, args: &str) -> Value {
    json!({"id": id, "path": path, "args": args, "extensions": ["*.rom"]})
}

fn flatpak(id: &str, app: &str) -> Value {
    console(
        id,
        json!({"launch": {"path": "flatpak", "args": "run @APPID@ -f"},
        "install": {"provider": "flatpak", "appIds": [app, "org.second.Choice"]}}),
    )
}

// spec 07 R13
#[test]
fn a_tile_made_by_hand_and_the_edits_of_a_known_one_stay() {
    let pc = Pc::linux(vec![console("nes", json!({})), console("tube", json!({"kind": "emulator"}))]);
    let by_hand = json!({"id": "mine", "path": "/nowhere", "note": 1, "z": [], "a": null});
    let edited = json!({"color": "#ffffff", "id": "nes", "label": "My NES", "path": "/bin/other", "args": "-x",
        "extensions": ["*.zip", "*.rom"], "mine": {"b": 1}});
    let rows = [by_hand, edited, json!("not a tile"), json!({"no": "id"}), row("tube", "/bin/tube", "")];
    let merged = pc.merge(&rows);
    assert_eq!(merged.rows, rows);
    assert_eq!(json!(merged.rows).to_string(), json!(rows).to_string());
    assert!(!merged.is_changed && merged.notes.is_empty());

    // The same id in the other file is another tile.
    let apps = Pc { kind: PackKind::App, ..pc };
    assert_eq!(apps.row(row("nes", "/nowhere", "")), row("nes", "/nowhere", ""));
}

#[test]
fn the_tile_of_an_emulator_becomes_the_one_of_the_ports() {
    let ports = json!({"portsOnly": true, "launch": null, "roms": {"extensions": []}});
    let pc = Pc::linux(vec![console("shadps4", ports)]);
    let old = json!({"id": "shadps4", "label": "My PS4", "path": "flatpak",
        "args": "run net.shadps4.shadPS4 -g", "romsPath": "emu/shadps4/", "scanDirs": true,
        "extensions": [], "mine": 1});
    let merged = pc.merge(&[old]);
    let new = json!({"id": "shadps4", "label": "My PS4", "path": "", "args": "", "romsPath": "emu/shadps4/",
        "extensions": [], "mine": 1, "portsOnly": true});
    assert_eq!(merged.rows, [new.clone()]);
    let said = &merged.notes[0];
    assert!(said.contains("net.shadps4.shadPS4") && said.contains("stay on the disk"), "{said}");
    assert!(!pc.merge(&[new]).is_changed);
}

// spec 07 R14
#[test]
fn a_launcher_is_repaired_only_when_it_starts_nothing() {
    let packs = || vec![console("nes", json!({"launch": {"path": "/bin/nes", "args": "-f"}}))];
    for system in [Os::Linux, Os::Windows] {
        let pc = Pc::on(system, packs());
        assert_eq!(pc.row(row("nes", "/bin/other", "-x")), row("nes", "/bin/other", "-x"));
        let merged = pc.merge(&[row("nes", "/gone/nes", "-x")]);
        assert_eq!(merged.rows, [row("nes", "/bin/nes", "-f")]);
        assert_eq!(merged.notes, [r#"nes: launcher updated — "/gone/nes" does not exist on this PC"#]);
        assert!(merged.is_changed);
    }
    // The pack's own program is missing: not installed, and the arguments are still the player's.
    let gone = console("nes", json!({"launch": {"path": "/gone/nes", "args": "-f"}}));
    let pc = Pc::linux(vec![gone]);
    assert_eq!(pc.row(row("nes", "/gone/nes", "-x")), row("nes", "/gone/nes", "-x"));
}

// spec 07 R15
#[test]
fn former_arguments_are_replaced_once_and_the_player_s_never() {
    let launch =
        json!({"launch": {"path": "/bin/nes", "args": "-new", "formerArgs": ["--config '@HOME@/x' -g"]}});
    let pc = Pc::linux(vec![console("nes", launch)]);
    for former in ["--config '@HOME@/x' -g", "--config '/home/player/x' -g"] {
        let merged = pc.merge(&[row("nes", "/bin/nes", former)]);
        assert_eq!(merged.rows, [row("nes", "/bin/nes", "-new")]);
        assert_eq!(pc.merge(&merged.rows), Merged { rows: merged.rows.clone(), ..Merged::default() });
    }
    assert_eq!(pc.row(row("nes", "/bin/nes", "-new -mine")), row("nes", "/bin/nes", "-new -mine"));
}

#[test]
fn a_tile_that_starts_retroarch_by_the_former_script_starts_it_directly() {
    let linux = ("@HOME@/.config/x", "/lib/nes.so", "/usr/bin/retroarch");
    let windows =
        ("@EMULATORS@/retroarch/x", "@EMULATORS@/cores/nes.dll", "@EMULATORS@/retroarch/retroarch.exe");
    for (system, (dest, core, program)) in [(Os::Linux, linux), (Os::Windows, windows)] {
        let line = |script: &str, core: &str, more: &str| {
            format!("{script}--config \"{dest}/nes.cfg\" {core}{more}")
        };
        let former = line("'/old/gamecore-retroarch-launch.py' ", "--core old.so", " --");
        let launch = json!({"kind": "retroarch", "core": core, "config": "nes.cfg", "formerArgs": [former]});
        let pc = Pc::on(system, vec![console("nes", json!({"config": {"dest": dest}, "launch": launch}))]);
        let own = line("", &format!("--libretro \"{core}\""), " --fullscreen");
        let script = "\"@GAMECORE_PATH@/scripts/gamecore-retroarch-launch.py\" ";
        for (present, expected) in [
            (former.clone(), own.clone()),
            (line(script, &format!("--core {core}"), " --"), own.clone()),
            // It never started anything.
            (line(script, "", ""), own.clone()),
            // The owner's core and what he added: the saves of one core are not read by another.
            (
                line(script, "--core '/my cores/other.so'", " --verbose --"),
                line("", "--libretro '/my cores/other.so'", " --verbose --fullscreen"),
            ),
            (line(script, "--core=other.so", " --"), line("", "--libretro=other.so", " --fullscreen")),
        ] {
            let merged = pc.merge(&[row("nes", "/bin/python3", &present)]);
            assert_eq!(merged.rows, [row("nes", program, &expected)], "{present}");
            assert_eq!(pc.merge(&merged.rows), Merged { rows: merged.rows.clone(), ..Merged::default() });
        }
    }
}

// The Python editions had more consoles than there are packs here, and the install takes their script away.
#[test]
fn a_console_without_a_pack_is_freed_of_the_former_script_too() {
    let config = r#"--config "@EMULATORS@/retroarch/gamecore/mastersystem.cfg""#;
    let script = r#""@GAMECORE_PATH@/scripts/gamecore-retroarch-launch.py""#;
    let core = r#""@EMULATORS@/retroarch/cores/genesis_plus_gx_libretro.dll""#;
    let python = "@GAMECORE_PATH@/python/tools/python.exe";
    for (system, program) in
        [(Os::Linux, "/usr/bin/retroarch"), (Os::Windows, "@EMULATORS@/retroarch/retroarch.exe")]
    {
        let pc = Pc::on(system, Vec::new());
        let merged = pc.merge(&[row("mastersystem", python, &format!("{script} {config} --core {core} --"))]);
        let own = format!("{config} --libretro {core} --fullscreen");
        assert_eq!(merged.rows, [row("mastersystem", program, &own)]);
        assert!(merged.is_changed && merged.notes[0].starts_with("mastersystem: launcher updated"));
        assert_eq!(pc.merge(&merged.rows), Merged { rows: merged.rows.clone(), ..Merged::default() });
        // Without a core it never started anything, and nobody here knows which.
        let broken = row("mastersystem", python, &format!("{script} {config}"));
        assert_eq!(pc.row(broken.clone()), broken);
    }
}

// spec 07 R24
#[test]
fn a_flatpak_tile_follows_the_applications_of_the_packs() {
    let pc = Pc::linux(vec![flatpak("n64", "com.rmg.RMG"), flatpak("psp", "org.ppsspp.PPSSPP")]);
    let args = |args: &str| pc.row(row("n64", "flatpak", args))["args"].as_str().unwrap().to_owned();
    // Of no pack, whatever options stand before it.
    assert_eq!(args("run --socket=x11 io.gopher64.gopher64"), "run @APPID@ -f");
    // Written out: it could not follow.
    assert_eq!(args("run com.rmg.RMG -x"), "run @APPID@ -f");
    assert_eq!(args("run --socket=x11 @APPID@ -mine"), "run --socket=x11 @APPID@ -mine");

    let literal = console("n64", json!({"launch": {"path": "flatpak", "args": "run org.second.Choice"}}));
    let pc = Pc::linux(vec![literal, flatpak("psp", "org.ppsspp.PPSSPP")]);
    let mine = row("n64", "flatpak", "run org.second.Choice --mine");
    assert_eq!(pc.row(mine.clone()), mine);
}

#[test]
fn a_native_program_of_the_pc_is_preferred() {
    let pack = |path: &str| {
        console(
            "gba",
            json!({"launch": {"path": "flatpak", "args": "run @APPID@",
            "preferIfPresent": {"path": path, "args": "-f"}}}),
        )
    };
    let added = |path| Pc::linux(vec![pack(path)]).merge(&[]).rows.swap_remove(0);
    assert_eq!(
        (&added("/bin/mgba")["path"], &added("/bin/mgba")["args"]),
        (&json!("/bin/mgba"), &json!("-f"))
    );
    assert_eq!(added("/gone/mgba")["path"], "flatpak");
}

// spec 07 R17
#[test]
fn a_list_the_owner_emptied_stays_and_a_missing_one_is_filled() {
    let pc = Pc::linux(vec![console(
        "gba",
        json!({
            "roms": {"extensions": ["*.gb", "*.gba"], "consoles": [
                {"id": "gb", "label": "GB", "ratio": "10:9", "extensions": ["*.gb"]},
                {"id": "gba", "label": "GBA", "ratio": "3:2", "extensions": ["*.gba"]}]},
            "scraper": {"libretro": ["Nintendo"]},
            "launch": {"path": "/bin/gba", "fullscreen": {"wmClass": ["mgba", "mGBA"], "ignore": ["menu"]}},
        }),
    )]);
    let merged =
        pc.merge(&[json!({"id": "gba", "path": "/bin/gba", "args": "", "extensions": ["*.zip", "*.gb"]})]);
    assert_eq!(
        merged.rows[0],
        json!({"id": "gba", "path": "/bin/gba", "args": "", "extensions": ["*.zip", "*.gb", "*.gba"],
            "libretroSystems": ["Nintendo"],
            "consoles": [{"id": "gb", "label": "GB", "ratio": "10:9", "extensions": ["*.gb"]},
                {"id": "gba", "label": "GBA", "ratio": "3:2", "extensions": ["*.gba"]}],
            "fullscreen": {"wm_class": ["mgba", "mGBA"], "timeout_s": 45, "ignore": ["menu"]}})
    );
    assert_eq!(
        merged.notes,
        [
            "gba: extensions gained *.gba",
            "gba: libretro systems filled in",
            "gba: consoles filled in (gb, gba)",
            "gba: fullscreen filled in",
        ]
    );
    assert_eq!(pc.merge(&merged.rows), Merged { rows: merged.rows.clone(), ..Merged::default() });

    let mut edited = merged.rows[0].clone();
    edited["consoles"] = json!([{"id": "gb", "label": "Mine", "extensions": []},
        {"id": "gba", "label": "GBA", "ratio": "1:1", "extensions": []}, {"id": "x"}]);
    edited["fullscreen"] = json!({"wm_class": ["mgba"], "timeout_s": 9});
    let row = pc.row(edited.clone());
    assert_eq!(row["consoles"][0], json!({"id": "gb", "label": "Mine", "extensions": [], "ratio": "10:9"}));
    assert_eq!(row["consoles"][1]["ratio"], "1:1");
    assert_eq!(row["fullscreen"], json!({"wm_class": ["mgba", "mGBA"], "timeout_s": 9, "ignore": ["menu"]}));

    for emptied in [json!({}), json!({"wm_class": []}), Value::Null] {
        edited["fullscreen"] = emptied.clone();
        assert_eq!(pc.row(edited.clone())["fullscreen"], emptied);
    }
}

// spec 07 R18, R19
#[test]
fn a_new_console_comes_only_when_installed_and_not_declined() {
    let packs =
        vec![console("a", json!({"order": 2})), console("b", json!({"order": 1})), console("c", json!({}))];
    let ids = |merged: &Merged| {
        merged.rows.iter().map(|row| row["id"].as_str().unwrap().to_owned()).collect::<Vec<_>>()
    };
    let mut pc = Pc::linux(packs);
    let merged = pc.merge(&[row("mine", "/bin/x", "")]);
    assert_eq!(ids(&merged), ["mine", "b", "a", "c"]);
    assert_eq!(merged.notes, ["b: added", "a: added", "c: added"]);

    pc.missing = vec!["a"];
    pc.removed = BTreeSet::from(["b".to_owned()]);
    let merged = pc.merge(&[]);
    assert_eq!(ids(&merged), ["c"]);
    assert_eq!(merged.notes, ["a: not added — its emulator is not installed", "c: added"]);
    pc.missing.push("c");
    assert!(!pc.merge(&[]).is_changed);

    pc.asked = Some(vec![id("a")]);
    let merged = pc.merge(&[]);
    assert_eq!((ids(&merged), merged.notes), (vec!["a".to_owned()], vec!["a: added".to_owned()]));
}

// spec 07 R21
#[test]
fn the_tile_of_a_split_system_works_and_gets_no_empty_twin() {
    let mut pc = Pc::linux(vec![
        console("dolphin", json!({"supersededBy": ["gamecube", "wii"]})),
        console("gamecube", json!({})),
        console("wii", json!({"sharesEmulator": "gamecube"})),
    ]);
    let old = row("dolphin", "/bin/dolphin", "");
    let merged = pc.merge(std::slice::from_ref(&old));
    assert_eq!(merged.rows, [old]);
    assert_eq!(merged.notes.len(), 2);
    assert!(merged.notes[0].starts_with("gamecube: not added — the dolphin tile still holds its games"));
    assert_eq!(pc.merge(&[]).rows.len(), 2);

    pc.removed = BTreeSet::from(["dolphin".to_owned()]);
    assert_eq!(pc.merge(&[]), Merged::default());
}
