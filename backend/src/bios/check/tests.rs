//! The verdicts, on made-up files and packs.

use std::fs;

use serde_json::{Value, json};

use super::*;
use crate::{
    bios::tests::{md5, pack},
    server::testing::TestServer,
};

const GOOD: &[u8] = b"a boot rom";

fn one_required(md5s: Value) -> Arc<Pack> {
    pack(
        "sys",
        json!({"dir": "@HOME@/sys", "files": [
            {"file": "boot.bin", "md5": md5s, "required": true, "note": "The boot ROM."}]}),
        json!({}),
    )
}

fn pc() -> TestServer {
    let server = TestServer::on(platform::Os::Windows);
    fs::create_dir(home(&server)).unwrap();
    server
}

fn home(server: &TestServer) -> PathBuf {
    server.app.paths.roots().home.join("sys")
}

fn console(server: &TestServer, pack: &Arc<Pack>) -> Console {
    report(&server.app, std::slice::from_ref(pack), &|_| true).pop().unwrap()
}

// spec 07 R56
#[test]
fn a_wrong_file_is_not_a_missing_one_and_refuses_nothing() {
    let server = pc();
    let pack = one_required(json!([md5(GOOD), md5(b"the other region")]));
    let absent = console(&server, &pack);
    assert_eq!((absent.status, absent.files[0].status), (Status::Absent, Status::Absent));
    // As the pack writes it, on both systems.
    let place = PathBuf::from(format!("{}/sys", server.app.paths.roots().home.display())).join("boot.bin");
    assert_eq!(absent.files[0].path, place.display().to_string());
    let sentence = missing_sentence(&server.app, &pack).unwrap();
    assert_eq!(
        sentence,
        format!(
            "The sys cannot start: boot.bin is missing. It belongs at {}. The boot ROM. Copy your file into \
             {}: GameCore puts it in its place.",
            place.display(),
            server.app.paths.bios().display()
        )
    );

    fs::write(&place, b"cut").unwrap();
    let wrong = console(&server, &pack);
    assert_eq!(wrong.status, Status::Mismatch);
    assert_eq!(wrong.files[0].actual_md5, md5(b"cut"));
    assert_eq!(wrong.files[0].expected_md5, format!("{} or {}", md5(GOOD), md5(b"the other region")));
    assert_eq!(missing_sentence(&server.app, &pack), None);

    // The verdict follows the file, without a restart.
    fs::write(&place, GOOD).unwrap();
    let right = console(&server, &pack);
    assert_eq!((right.status, right.files[0].verified), (Status::Ok, true));
    assert_eq!(right.files[0].actual_md5, "");
}

#[test]
fn a_file_without_a_hash_is_never_called_verified() {
    let server = pc();
    fs::write(home(&server).join("boot.bin"), b"any version").unwrap();
    let found = console(&server, &one_required(json!([])));
    assert_eq!((found.status, found.files[0].verified), (Status::Ok, false));
}

// spec 07 R57
#[test]
fn an_optional_file_never_turns_a_console_red_nor_refuses_a_game() {
    let server = pc();
    let pack = pack(
        "sys",
        json!({"dir": "@HOME@/sys", "files": [
            {"file": "extra.bin", "md5": md5(GOOD), "required": false, "note": "Some discs."}]}),
        json!({}),
    );
    for content in [None, Some(b"another region")] {
        if let Some(content) = content {
            fs::write(home(&server).join("extra.bin"), content).unwrap();
        }
        let found = console(&server, &pack);
        assert_eq!(found.status, Status::Ok);
        assert_ne!(found.files[0].status, Status::Ok, "its own line still says it");
        assert_eq!(missing_sentence(&server.app, &pack), None);
    }
}

// spec 07 R57, R58
#[test]
fn a_pack_that_nobody_knows_refuses_nothing_and_the_summary_says_null() {
    let server = pc();
    let nobody = PackId::parse("nothing-like-this").unwrap();
    assert_eq!(crate::bios::launch_blocker(&server.app, &nobody), None);
    // A pack without system files either.
    let bare = pack("bare", Value::Null, json!({}));
    assert!(missing_sentence(&server.app, &bare).is_none());
    assert!(report(&server.app, &[bare], &|_| true).is_empty());
    // The catalogue cannot be read: not the same report as "something is missing".
    if packs_are_not_there(&server) {
        assert_eq!(crate::bios::summary(&server.app), json!({"ok": null, "systems": {}}));
    }
}

fn packs_are_not_there(server: &TestServer) -> bool {
    crate::packs::every_pack(&server.app).is_err()
}

// spec 07 R59
#[test]
fn a_scanned_folder_counts_its_own_files_only_and_checking_writes_nothing() {
    let server = pc();
    let any = pack(
        "sys",
        json!({"dir": "@HOME@/sys", "anyFile": {"required": true, "note": "Any image.", "minSize": 5}}),
        json!({}),
    );
    let sub = home(&server).join("NTSC-J");
    fs::create_dir(&sub).unwrap();
    fs::write(sub.join("dump.bin"), GOOD).unwrap();
    fs::write(home(&server).join("own.nvm"), b"tiny").unwrap();
    let found = console(&server, &any);
    assert_eq!(found.status, Status::Absent);
    let sentence = missing_sentence(&server.app, &any).unwrap();
    let shown = format!("{}/sys", server.app.paths.roots().home.display());
    assert!(sentence.contains(&format!("there is no BIOS in {shown}. Any image.")), "{sentence}");
    let row = serde_json::to_value(&found).unwrap();
    assert_eq!((&row["files"][0]["file"], &row["files"][0]["any_file"]), (&json!(""), &json!(true)));

    let dump = home(&server).join("dump.bin");
    fs::write(&dump, GOOD).unwrap();
    let before = fs::metadata(&dump).unwrap().modified().unwrap();
    assert_eq!(console(&server, &any).status, Status::Ok);
    assert_eq!(fs::metadata(&dump).unwrap().modified().unwrap(), before);
    assert_eq!(fs::read_dir(home(&server)).unwrap().count(), 3);
}

#[test]
fn a_firmware_is_there_when_its_folder_holds_something() {
    let server = pc();
    let pack = pack(
        "sys",
        json!({"dir": "@HOME@/sys", "firmware":
            {"label": "Firmware", "dir": "@HOME@/sys/fw", "required": true, "note": "Yours."}}),
        json!({}),
    );
    fs::create_dir(home(&server).join("fw")).unwrap();
    assert_eq!(console(&server, &pack).status, Status::Absent);
    fs::write(home(&server).join("fw/00"), b"x").unwrap();
    let found = console(&server, &pack);
    assert_eq!((found.status, found.files[0].file.as_str()), (Status::Ok, "Firmware"));
}

#[test]
fn the_folder_is_the_one_of_the_program_that_starts() {
    let server = pc();
    let pack = pack(
        "sys",
        json!({"dir": "@HOME@/flatpak", "nativeDir": "@HOME@/native", "files": []}),
        json!({"launch": {"path": "flatpak", "preferIfPresent": {"path": "mgba-qt"}}}),
    );
    let home = &server.app.paths.roots().home;
    assert_eq!(folder_of(&server.app, &pack).unwrap(), home.join("native"));
    server.pc().refuse("programs", true);
    assert_eq!(folder_of(&server.app, &pack).unwrap(), home.join("flatpak"));
}

#[test]
fn the_consoles_come_in_the_order_of_the_grid() {
    let server = pc();
    let block = || json!({"dir": "@HOME@/x", "files": []});
    let packs = [
        pack("last", block(), json!({})),
        pack("b", block(), json!({"order": 2})),
        pack("a", block(), json!({"order": 2})),
        pack("first", block(), json!({"order": 1})),
    ];
    let ids: Vec<String> = report(&server.app, &packs, &|id| id.as_str() == "a")
        .iter()
        .map(|it| format!("{}{}", it.id, it.installed))
        .collect();
    assert_eq!(ids, ["firstfalse", "atrue", "bfalse", "lastfalse"]);
}

// spec 07 R60
#[test]
fn nothing_about_system_files_holds_a_link() {
    let table = include_str!("../../../data/known_bios.json");
    let sources = [
        table,
        include_str!("../check.rs"),
        include_str!("../identify.rs"),
        include_str!("../intake.rs"),
        include_str!("../place.rs"),
        include_str!("../watch.rs"),
        include_str!("../zip_file.rs"),
        include_str!("../../../../docs/architecture/bios.md"),
    ];
    for source in sources {
        for link in ["http://", "https://", "ftp://", "www."] {
            assert!(!source.contains(link));
        }
    }
}
