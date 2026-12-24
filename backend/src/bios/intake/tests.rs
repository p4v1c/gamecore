//! What nobody vouched for: archives, wrong folders.

use std::{fs, io::Read, process::Command};

use crate::{
    bios::{
        place::Outcome,
        tests::{Console, of, prod_keys, ps1},
    },
    emulators::testing::zip_of,
};

fn keys() -> String {
    String::from_utf8(prod_keys("a")).unwrap()
}

#[test]
fn a_zip_in_a_zip_is_opened_and_what_is_not_known_is_counted() {
    let mut pc = Console::new();
    let inner = zip_of(&[("keys/whatever", &keys())]);
    let outer = zip_of(&[("README.txt", b"hi".as_slice()), ("x.bin", b"?????"), ("in.zip", &inner)]);
    let rows = pc.drop(&[("pack.zip", &outer)]);
    let seen: Vec<_> = rows.iter().map(|row| (row.file.as_str(), row.outcome)).collect();
    assert_eq!(seen, [("pack.zip", Outcome::Filed), ("pack.zip", Outcome::Unknown)]);
    assert_eq!(rows[1].reason, "1 other file in it: not known to GameCore.");
    assert!(!pc.dropped(".work").exists());
}

// spec 07 R65
#[test]
fn an_unsafe_member_reaches_nothing() {
    let mut pc = Console::new();
    let evil = zip_of(&[("../../evil", &keys()), ("/abs/evil", &keys()), ("a\\..\\evil", &keys())]);
    let rows = pc.drop(&[("evil.zip", &evil)]);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].reason, "Nothing in it is a BIOS, firmware or key file GameCore knows.");
    assert!(!pc.server.folder.path().join("evil").exists() && !pc.app().paths.emulators().exists());
}

#[test]
fn a_member_keeps_no_name_that_means_something_else() {
    let mut pc = Console::new();
    let zip = zip_of(&[("C:\\x\\bios.bin:hidden", &ps1())]);
    assert_eq!(pc.drop(&[("a.zip", &zip)])[0].outcome, Outcome::Filed);
    let names: Vec<_> = fs::read_dir(pc.placed("duckstation/bios")).unwrap().flatten().collect();
    assert_eq!(names.len(), 1);
    assert_eq!(names[0].file_name(), "bios.bin_hidden");
}

// spec 07 R65
#[test]
fn a_hostile_or_damaged_archive_is_a_sentence_and_the_rest_goes_on() {
    let mut pc = Console::new();
    pc.watcher.limits.unpacked = 1000;
    pc.watcher.limits.members_size = 1000;
    let names: Vec<String> = (0..50).map(|number| format!("{number}")).collect();
    let many: Vec<(&str, &str)> = names.iter().map(|name| (name.as_str(), "")).collect();
    let mut locked = zip_of(&[("k", &keys())]);
    let list = locked.windows(4).position(|bytes| bytes == b"PK\x01\x02").unwrap();
    locked[list + 8] |= 1; // the flag, in the list of members
    let whole = zip_of(&[("k", &keys())]);
    let mut wrong = whole.clone();
    wrong[40] ^= 0xFF; // in the packed bytes
    let rows = pc.drop(&[
        ("bomb.zip", &zip_of(&[("x", &"0".repeat(5000))])),
        ("many.zip", &zip_of(&many)),
        ("locked.zip", &locked),
        ("cut.zip", &whole[..whole.len() - 30]),
        ("wrong.zip", &wrong),
        ("a.7z", b"7z\xbc\xaf\x27\x1c........"),
        ("a.rar", b"Rar!\x1a\x07........"),
        ("z.keys", &prod_keys("a")),
    ]);
    assert!(of(&rows, "bomb.zip").reason.starts_with("It expands to more than"));
    assert!(of(&rows, "many.zip").reason.starts_with("It holds more than"));
    assert!(of(&rows, "locked.zip").reason.starts_with("It has a password."));
    assert_eq!(of(&rows, "cut.zip").outcome, Outcome::Unknown);
    assert_eq!(of(&rows, "wrong.zip").reason, "It could not be read. Copy it again.");
    assert!(of(&rows, "a.7z").reason.contains("Make it a zip"));
    assert!(of(&rows, "a.rar").reason.starts_with("rar archives"));
    assert_eq!(of(&rows, "z.keys").outcome, Outcome::Filed);
    assert!(!pc.dropped(".work").exists());
}

const HUGE: &str = "GAMECORE_TEST_HUGE_ZIP";
const MEMBER: u64 = 128 << 20;

/// Not a test of its own: the process the next one measures. Its peak is of one zip then, not of every test.
#[test]
fn opens_a_huge_member() {
    let Some(zip) = std::env::var_os(HUGE).map(std::path::PathBuf::from) else { return };
    let limits = super::Limits { spare_room: 0, ..super::Limits::default() };
    let mut opened = super::Opened::new(zip.with_file_name("work"), &limits);
    let members = opened.unpack("huge.zip", &zip).unwrap();
    assert_eq!(fs::metadata(&members[0].1).unwrap().len(), MEMBER);
    let status = fs::read_to_string("/proc/self/status").unwrap_or_default();
    println!("{}", status.lines().find(|line| line.starts_with("VmHWM:")).unwrap_or_default());
}

/// A dropped game, or a bomb: the server must live through it. Measured where the system tells it, on Linux.
// spec 07 R65
#[test]
fn a_huge_member_does_not_go_through_the_memory() {
    let folder = tempfile::tempdir().unwrap();
    let zip = folder.path().join("huge.zip");
    let mut writer = zip::ZipWriter::new(fs::File::create(&zip).unwrap());
    writer.start_file("disc.iso", zip::write::SimpleFileOptions::default()).unwrap();
    std::io::copy(&mut std::io::repeat(0).take(MEMBER), &mut writer).unwrap();
    writer.finish().unwrap();
    let ended = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "--nocapture", "bios::intake::tests::opens_a_huge_member"])
        .env(HUGE, &zip)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&ended.stdout);
    assert!(ended.status.success(), "{said}");
    let peak = said.split_once("VmHWM:").and_then(|(_, rest)| rest.split_whitespace().next());
    if let Some(peak) = peak {
        let kilobytes: u64 = peak.parse().unwrap();
        assert!(kilobytes << 10 < MEMBER / 2, "it took {kilobytes} kB");
    }
}

#[test]
fn a_full_disk_is_said_and_tried_again() {
    let mut pc = Console::new();
    pc.watcher.limits.spare_room = 1 << 60;
    let row = &pc.drop(&[("k.zip", &zip_of(&[("k", &keys())]))])[0];
    assert_eq!(row.outcome, Outcome::Failed);
    let reason = "It could not be opened: not enough free space to open it. GameCore will try again.";
    assert_eq!(row.reason, reason);
}

#[test]
fn zips_in_zips_have_an_end() {
    let mut pc = Console::new();
    let mut zip = zip_of(&[("k", &keys())]);
    for _ in 0..3 {
        zip = zip_of(&[("in.zip", &zip)]);
    }
    assert_eq!(pc.drop(&[("deep.zip", &zip)])[0].reason, "Zips nested too deep.");
}

// spec 07 R68
#[test]
fn links_are_not_followed() {
    let mut pc = Console::new();
    let elsewhere = pc.server.folder.path().join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    fs::write(elsewhere.join("prod.keys"), prod_keys("a")).unwrap();
    platform::files::link_dir(&pc.dropped("link"), &elsewhere).unwrap();
    assert!(pc.look().is_empty());
}

// spec 07 R72
#[test]
fn a_wrong_folder_does_not_fill_the_tv() {
    let mut pc = Console::new();
    pc.watcher.limits.rows = 3;
    for number in 0..9 {
        pc.put(&[(&format!("{number}.bin"), b"?")]);
    }
    let rows = pc.look();
    assert_eq!((rows.len(), rows[3].file.as_str()), (4, "6 more files"));

    pc.watcher.limits.files = 5;
    let rows = pc.look();
    assert!(of(&rows, "The bios folder").reason.contains("the first 5 only"));
}
