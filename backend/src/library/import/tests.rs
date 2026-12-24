use std::fs;

use platform::Os;
use serde_json::{Value, json};
use tempfile::TempDir;

use super::*;

/// A data folder as the Linux edition leaves it.
fn linux_pc() -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    for (name, text) in [
        ("emu/melonds/Kart (Europe).nds", "rom"),
        ("emu/melonds/Kart (Europe).sav", "save"),
        ("emu/covers/melonds/Kart (Europe).png", "png"),
        ("emu/profile-saves/abc123/melonds/game.sav", "profile save"),
        ("emu/lutris/fifa.lutris", "launcher"),
        ("config/theme.json", r#"{"active": "shelf"}"#),
        (
            "config/per-game/melonds/game.json",
            r#"{"rom": "/userdata/emu/melonds/g.nds", "tool": ["/home/gc/x"]}"#,
        ),
        ("config/systems.json", "[]"),
        ("config/session.json", "{}"),
        ("config/catalog.d/melonds.json", "{}"),
        ("addons/rom-manager/venv/python", "elf"),
        ("logs/backend.log", "log"),
    ] {
        put(&folder.path().join("userdata").join(name), text);
    }
    let database = rusqlite::Connection::open(folder.path().join("userdata/config/playtime.db")).unwrap();
    database
        .execute_batch("CREATE TABLE playtime (game_key TEXT); INSERT INTO playtime VALUES ('Kart')")
        .unwrap();
    folder
}

fn put(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn order(folder: &TempDir, is_apply: bool) -> Order {
    let (source, dest) = (folder.path().join("userdata"), folder.path().join("GameCoreData"));
    Order { source, dest, is_apply, linux_root: "/userdata".to_owned() }
}

fn import(order: &Order) -> Result<String> {
    let sandbox = tempfile::tempdir().unwrap();
    run(order, &platform::fake(sandbox.path(), Os::Windows))
}

fn read(path: PathBuf) -> String {
    fs::read_to_string(path).unwrap()
}

// library.md I1
#[test]
fn a_plan_writes_nothing() {
    let folder = linux_pc();
    let report = import(&order(&folder, false)).unwrap();
    assert!(report.contains("Plan only") && !folder.path().join("GameCoreData").exists(), "{report}");
}

// library.md I2, I9
#[test]
fn games_saves_and_hours_keep_their_place() {
    let folder = linux_pc();
    let order = order(&folder, true);
    let report = import(&order).unwrap();
    for name in [
        "emu/melonds/Kart (Europe).nds",
        "emu/melonds/Kart (Europe).sav",
        "emu/covers/melonds/Kart (Europe).png",
        "emu/profile-saves/abc123/melonds/game.sav",
        "config/theme.json",
        "config/playtime.db",
    ] {
        assert_eq!(
            fs::read(order.dest.join(name)).unwrap(),
            fs::read(order.source.join(name)).unwrap(),
            "{name}"
        );
    }
    assert!(report.contains("integrity check ok"), "{report}");
    assert_eq!(fs::read_dir(order.dest.join("logs/import")).unwrap().count(), 1);
    let date =
        |root: &Path| fs::metadata(root.join("emu/melonds/Kart (Europe).nds")).unwrap().modified().unwrap();
    assert_eq!(date(&order.dest), date(&order.source));
}

// library.md I3
#[test]
fn what_is_of_linux_only_is_put_aside() {
    let folder = linux_pc();
    let order = order(&folder, true);
    import(&order).unwrap();
    for name in [
        "config/systems.json",
        "config/session.json",
        "config/catalog.d/melonds.json",
        "addons/rom-manager/venv/python",
        "logs/backend.log",
        "emu/lutris/fifa.lutris",
    ] {
        assert!(!order.dest.join(name).exists() && order.dest.join(ASIDE).join(name).is_file(), "{name}");
    }
}

// library.md I4
#[test]
fn a_file_already_there_is_kept_and_the_other_put_aside() {
    let folder = linux_pc();
    let order = order(&folder, true);
    put(&order.dest.join("config/theme.json"), "mine");
    let report = import(&order).unwrap();
    assert_eq!(read(order.dest.join("config/theme.json")), "mine");
    assert!(read(order.dest.join("linux-import/config/theme.json")).contains("shelf"));
    assert!(report.contains("already in the destination"), "{report}");
}

// library.md I5
#[test]
fn paths_of_the_old_folder_lead_into_the_new_one() {
    let folder = linux_pc();
    let order = order(&folder, true);
    let report = import(&order).unwrap();
    let name = "config/per-game/melonds/game.json";
    let fixed: Value = serde_json::from_str(&read(order.dest.join(name))).unwrap();
    let game = order.dest.join("emu").join("melonds").join("g.nds");
    assert_eq!(fixed, json!({"rom": game, "tool": ["/home/gc/x"]}));
    assert!(report.contains("Linux path left as it is: /home/gc/x"), "{report}");
    assert!(read(order.dest.join(ASIDE).join(name)).contains("/userdata/emu"));
}

// library.md I6
#[test]
fn names_this_system_refuses_are_changed_and_none_is_lost() {
    let folder = tempfile::tempdir().unwrap();
    for name in ["Zelda: Oracle.gbc", "Zelda_ Oracle.gbc", "tetris.gb", "Tetris.gb"] {
        put(&folder.path().join("userdata/emu/gb").join(name), name);
    }
    let plan = plan::make(&order(&folder, false), &|name| name.replace(':', "_"));
    let to: Vec<&str> = plan.copies.iter().map(|copy| copy.to.as_str()).collect();
    let wanted = [
        "emu/gb/Tetris.gb",
        "emu/gb/Zelda_ Oracle.gbc",
        "emu/gb/Zelda_ Oracle (2).gbc",
        "emu/gb/tetris (2).gb",
    ];
    assert_eq!((to.as_slice(), plan.renamed.len()), (wanted.as_slice(), 3));
}

// library.md I7
#[test]
fn a_link_is_reported_and_not_followed() {
    let folder = linux_pc();
    let order = order(&folder, false);
    put(&folder.path().join("usb/game.iso"), "iso");
    fs::create_dir(order.source.join("volumes")).unwrap();
    files::link_dir(&order.source.join("volumes/USB"), &folder.path().join("usb")).unwrap();
    let plan = plan::make(&order, &str::to_owned);
    assert_eq!(plan.links, ["volumes/USB"]);
    assert!(!plan.copies.iter().any(|copy| copy.from.contains("game.iso")));
}

// library.md I8
#[test]
fn a_second_run_only_does_what_is_left() {
    let folder = linux_pc();
    let order = order(&folder, true);
    import(&order).unwrap();
    let (rom, save) =
        (order.dest.join("emu/melonds/Kart (Europe).nds"), order.dest.join("emu/melonds/Kart (Europe).sav"));
    // The first run was cut here.
    fs::rename(&rom, order.dest.join("emu/melonds/Kart (Europe).nds.importing")).unwrap();
    fs::write(&save, "played since").unwrap();
    import(&order).unwrap();
    assert_eq!((read(rom), read(save)), ("rom".to_owned(), "played since".to_owned()));
    assert!(!order.dest.join("emu/melonds/Kart (Europe).nds.importing").exists());
    assert!(!order.dest.join("linux-import/emu/covers").exists());
}

// library.md I10
#[test]
fn a_wrong_pair_of_folders_is_refused() {
    let folder = linux_pc();
    let place = |name: &str| folder.path().join(name);
    fs::create_dir(place("photos")).unwrap();
    for (source, dest, why) in [
        ("userdata", "userdata", "contain each other"),
        ("userdata", "userdata/win", "contain each other"),
        ("userdata", "", "contain each other"),
        ("photos", "to", "not the data of a GameCore"),
        ("absent", "to", "is not a folder"),
    ] {
        let order = Order {
            source: place(source),
            dest: place(dest),
            is_apply: true,
            linux_root: "/userdata".to_owned(),
        };
        assert!(import(&order).unwrap_err().words().contains(why), "{source} {dest}");
    }
}

#[test]
fn the_words_of_the_command_are_read() {
    let read = |words: &str| {
        let words: Vec<String> = words.split(' ').map(str::to_owned).collect();
        read_order(&words, PathBuf::from("/own"))
    };
    let order = read("/disk/userdata --apply").unwrap();
    assert!(order.is_apply && order.dest.ends_with("own") && order.linux_root == "/userdata");
    assert!(read("/a --to /b --linux-root /data").unwrap().dest.ends_with("b"));
    for wrong in ["", "--apply", "/a /b", "/a --to", "/a --force"] {
        assert!(read(wrong).is_none(), "{wrong}");
    }
}

// library.md I5, I8
#[test]
fn a_file_copied_with_its_old_paths_is_repaired_by_the_next_run() {
    let folder = linux_pc();
    let order = order(&folder, true);
    let name = "config/per-game/melonds/game.json";
    let to = order.dest.join(name);
    fs::create_dir_all(to.parent().unwrap()).unwrap();
    platform::fake(folder.path(), Os::Windows).disks.copy_file(&order.source.join(name), &to).unwrap();
    import(&order).unwrap();
    assert!(!read(to).contains("/userdata/"));
    assert!(read(order.dest.join(ASIDE).join(name)).contains("/userdata/"));
}

// library.md I5, I8
#[test]
fn a_cut_between_the_original_and_the_file_with_new_paths_is_finished() {
    let folder = linux_pc();
    let order = order(&folder, true);
    import(&order).unwrap();
    let to = order.dest.join("config/per-game/melonds/game.json");
    let whole = read(to.clone());
    fs::remove_file(&to).unwrap();
    import(&order).unwrap();
    assert_eq!(read(to), whole);
}

// library.md I8
#[test]
fn a_second_run_after_a_good_one_has_nothing_to_say() {
    let folder = linux_pc();
    let order = order(&folder, true);
    put(&order.dest.join("config/theme.json"), "mine");
    import(&order).unwrap();
    let again = import(&order).unwrap();
    assert!(again.contains("Copied: 0 file(s) to their place, 0 to"), "{again}");
    assert!(!again.contains("NOT copied"), "{again}");
}

// library.md I4
#[test]
fn a_journal_never_lands_beside_the_database_of_another_pc() {
    let folder = linux_pc();
    let order = order(&folder, true);
    let source = order.source.join("config/playtime.db");
    // Linux was cut in the middle of a write: its journal is left beside its database.
    let connection = rusqlite::Connection::open(&source).unwrap();
    connection
        .execute_batch(
            "PRAGMA cache_size = 1; BEGIN; CREATE TABLE more (x);
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 3000)
             INSERT INTO more SELECT hex(randomblob(200)) FROM n;",
        )
        .unwrap();
    let journal = order.source.join("config/playtime.db-journal");
    let (database, hot) = (fs::read(&source).unwrap(), fs::read(&journal).unwrap());
    drop(connection);
    fs::write(&source, database).unwrap();
    fs::write(&journal, hot).unwrap();
    // This PC has played already.
    let own = order.dest.join("config/playtime.db");
    fs::create_dir_all(own.parent().unwrap()).unwrap();
    rusqlite::Connection::open(&own)
        .unwrap()
        .execute_batch(
            "CREATE TABLE mine (k TEXT);
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 500)
             INSERT INTO mine SELECT 'hours of this PC ' || i FROM n;",
        )
        .unwrap();
    import(&order).unwrap();
    assert!(!order.dest.join("config/playtime.db-journal").exists());
    assert!(order.dest.join(ASIDE).join("config/playtime.db-journal").is_file());
    let connection = rusqlite::Connection::open(&own).unwrap();
    let count = connection.query_row("SELECT count(*) FROM mine", [], |row| row.get::<_, i64>(0));
    let check = connection.query_row("PRAGMA integrity_check", [], |row| row.get::<_, String>(0));
    assert_eq!((count.unwrap(), check.unwrap().as_str()), (500, "ok"));
}

// library.md I2
#[test]
fn a_database_cut_in_a_write_comes_with_its_journal_which_goes_first() {
    let folder = linux_pc();
    let order = order(&folder, true);
    put(&order.source.join("config/playtime.db-journal"), "journal");
    let names = || {
        let plan = plan::make(&order, &str::to_owned);
        let copies = plan.copies.into_iter().map(|copy| copy.to);
        copies.filter(|name| name.contains("playtime")).collect::<Vec<_>>()
    };
    assert_eq!(names(), ["config/playtime.db-journal", "config/playtime.db"]);
    // Cut between the two.
    let journal = order.dest.join("config/playtime.db-journal");
    fs::create_dir_all(journal.parent().unwrap()).unwrap();
    let machine = platform::fake(folder.path(), Os::Windows);
    machine.disks.copy_file(&order.source.join("config/playtime.db-journal"), &journal).unwrap();
    assert_eq!(names(), ["config/playtime.db"]);
}
