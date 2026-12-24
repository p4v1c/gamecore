//! One question everywhere: is the program whole, and is what the player put there still there?

use std::{collections::BTreeMap, env, process::Command};

use tempfile::TempDir;

use super::*;

type Files<'a> = &'a [(&'a str, &'a str)];

const V1: Files = &[("a.exe", "1"), ("b.dll", "1"), ("old/z", "1")];
const V2: Files = &[("a.exe", "2"), ("b.dll", "2"), ("c/new", "2")];

fn write(folder: &Path, files: Files) {
    for (name, text) in files {
        let file = folder.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
}

fn put_kept(root: &Path, files: Files, version: &str, keep: &[String]) -> Result<()> {
    let store = Store::open(root)?;
    let staged = store.staging("emu");
    write(&staged, files);
    store.commit("emu", &staged, "emu", Origin { version: version.into(), ..Origin::default() }, keep)
}

fn put(root: &Path, files: Files, version: &str) -> Result<()> {
    put_kept(root, files, version, &[])
}

fn remove(root: &Path) -> Result<usize> {
    Store::open(root)?.remove("emu", "emu")
}

fn tree(folder: &Path) -> BTreeMap<String, String> {
    let row = |file: PathBuf| (relative(&file, folder).unwrap(), fs::read_to_string(&file).unwrap());
    files_of(folder).into_iter().map(row).collect()
}

fn texts(files: Files) -> BTreeMap<String, String> {
    files.iter().map(|(name, text)| ((*name).to_owned(), (*text).to_owned())).collect()
}

fn version(root: &Path) -> Option<String> {
    read_receipt(root, "emu").unwrap().map(|receipt| receipt.version)
}

fn root() -> (TempDir, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().join("emulators");
    (folder, root)
}

// ── install, update, remove ──

// spec 07 R33
#[test]
fn an_update_replaces_ours_and_keeps_theirs() {
    let (_folder, root) = root();
    put(&root, &[("a.exe", "1"), ("lib/x.dll", "1"), ("def.ini", "1")], "1").unwrap();
    let emu = root.join("emu");
    write(&emu, &[("saves/game.sav", "mine"), ("new.txt", "mine"), ("def.ini", "edited")]);
    let new: Files = &[("a.exe", "2"), ("b/y.dll", "2"), ("new.txt", "ship"), ("def.ini", "2")];
    put_kept(&root, new, "2", &["def.ini".into()]).unwrap();
    let expected: Files = &[
        ("a.exe", "2"),
        ("b/y.dll", "2"),
        ("new.txt", "mine"),
        ("def.ini", "edited"),
        ("saves/game.sav", "mine"),
    ];
    assert_eq!(tree(&emu), texts(expected));
    assert!(!emu.join("lib").exists());
    let receipt = read_receipt(&root, "emu").unwrap().unwrap();
    assert_eq!((receipt.schema, receipt.version.as_str(), receipt.dir.as_str()), (1, "2", "emu"));
    assert_eq!(receipt.files, ["a.exe", "b/y.dll", "def.ini"]);
}

// spec 07 R33
#[test]
fn a_folder_copied_by_hand_is_adopted() {
    let (_folder, root) = root();
    write(&root.join("emu"), &[("a.exe", "old"), ("save", "mine")]);
    put(&root, &[("a.exe", "2")], "2").unwrap();
    assert_eq!(tree(&root.join("emu")), texts(&[("a.exe", "2"), ("save", "mine")]));
}

#[test]
fn a_removal_leaves_what_the_player_put_there() {
    let (_folder, root) = root();
    put(&root, &[("a.exe", "1"), ("lib/deep/x", "1")], "1").unwrap();
    write(&root.join("emu"), &[("sav", "mine")]);
    assert_eq!(remove(&root).unwrap(), 2);
    assert_eq!(tree(&root.join("emu")), texts(&[("sav", "mine")]));
    assert!(!root.join("emu/lib").exists());
    assert_eq!(version(&root), None);

    fs::remove_file(root.join("emu/sav")).unwrap();
    put(&root, V1, "1").unwrap();
    remove(&root).unwrap();
    assert!(!root.join("emu").exists());
}

#[test]
fn a_read_only_file_is_updated_and_removed() {
    let (_folder, root) = root();
    let lock = || {
        let file = root.join("emu/doc.txt");
        let mut rights = fs::metadata(&file).unwrap().permissions();
        rights.set_readonly(true);
        fs::set_permissions(&file, rights).unwrap();
    };
    put(&root, &[("a.exe", "1"), ("doc.txt", "1")], "1").unwrap();
    lock();
    put(&root, &[("a.exe", "2"), ("doc.txt", "2")], "2").unwrap();
    lock();
    remove(&root).unwrap();
    assert!(!root.join("emu").exists() && !root.join(".prev/emu").exists());
}

#[test]
fn a_folder_the_player_moved_to_another_disk_stays_linked() {
    let (folder, root) = root();
    put(&root, &[("a.exe", "1"), ("big/readme.txt", "1")], "1").unwrap();
    let elsewhere = folder.path().join("elsewhere");
    fs::rename(root.join("emu/big"), &elsewhere).unwrap();
    files::link_dir(&root.join("emu/big"), &elsewhere).unwrap();
    remove(&root).unwrap();
    assert!(root.join("emu/big").is_dir());
}

// spec 07 R33
#[test]
fn a_file_the_archive_brought_under_another_case_is_not_the_players() {
    let (_folder, root) = root();
    put(&root, &[("a.exe", "1"), ("Lib/X.dll", "1")], "1").unwrap();
    put(&root, &[("a.exe", "2"), ("lib/x.dll", "2")], "2").unwrap();
    assert_eq!(fs::read_to_string(root.join("emu/lib/x.dll")).unwrap(), "2");
    assert_eq!(tree(&root.join("emu")).len(), 2);
    remove(&root).unwrap();
    assert!(!root.join("emu").exists());
}

// ── what goes wrong ──

const VICTIM: &str = "GAMECORE_TEST_STORE";

/// Not a test of its own: the process the others cut. It updates to the second version, or only repairs.
#[test]
fn victim() {
    let Some(root) = env::var_os(VICTIM).map(PathBuf::from) else { return };
    if env::var_os("GAMECORE_TEST_REMOVE").is_some() {
        remove(&root).unwrap();
    } else if is_unfinished(&root) {
        Store::open(&root).unwrap();
    } else {
        put(&root, V2, "2").unwrap();
    }
}

fn cut(root: &Path, point: &str, is_removal: bool) {
    let mut victim = Command::new(env::current_exe().unwrap());
    victim.args(["--exact", "emulators::store::tests::victim"]).env(VICTIM, root);
    if is_removal {
        victim.env("GAMECORE_TEST_REMOVE", "1");
    }
    let ended = victim.env("GAMECORE_CRASH_AT", point).output().unwrap();
    assert_eq!(ended.status.code(), Some(99), "the point {point:?} was not met");
}

/// The first version, and a save.
fn first() -> (TempDir, PathBuf) {
    let (folder, root) = root();
    put(&root, V1, "1").unwrap();
    write(&root.join("emu"), &[("save", "mine")]);
    (folder, root)
}

const EVERY_CUT: [&str; 8] = [
    "install:journal",
    "install:out 0",
    "install:out 1",
    "install:out 2",
    "install:in 0",
    "install:in 1",
    "install:in 2",
    "install:receipt",
];

// spec 07 R34
#[test]
fn a_cut_at_any_point_ends_with_a_whole_version() {
    let old: Files = &[("a.exe", "1"), ("b.dll", "1"), ("old/z", "1"), ("save", "mine")];
    let new: Files = &[("a.exe", "2"), ("b.dll", "2"), ("c/new", "2"), ("save", "mine")];
    for (point, expected, number) in
        EVERY_CUT.iter().map(|point| (*point, old, "1")).chain([("install:done", new, "2")])
    {
        let (_folder, root) = first();
        cut(&root, point, false);
        assert!(is_unfinished(&root), "{point}");
        drop(Store::open(&root).unwrap());
        assert_eq!(tree(&root.join("emu")), texts(expected), "{point}");
        assert_eq!(version(&root).as_deref(), Some(number), "{point}");
        assert!(!is_unfinished(&root), "{point}");
        // Nothing of it stands in the way of the next try.
        put(&root, V2, "2").unwrap();
        assert_eq!(tree(&root.join("emu")), texts(new), "{point}");
    }
}

// spec 07 R34
#[test]
fn the_repair_may_be_cut_too() {
    for point in ["undo:moved back", "undo:receipt"] {
        let (_folder, root) = first();
        cut(&root, "install:receipt", false);
        cut(&root, point, false);
        drop(Store::open(&root).unwrap());
        let mut expected = texts(V1);
        expected.insert("save".into(), "mine".into());
        assert_eq!(tree(&root.join("emu")), expected, "{point}");
        assert_eq!(version(&root).as_deref(), Some("1"), "{point}");
    }
}

// spec 07 R34
#[test]
fn a_first_install_cut_short_leaves_nothing() {
    let (_folder, root) = root();
    fs::create_dir(&root).unwrap();
    cut(&root, "install:receipt", false);
    assert!(root.join("emu/a.exe").is_file());
    drop(Store::open(&root).unwrap());
    assert!(!root.join("emu/a.exe").exists());
    assert_eq!(version(&root), None);
}

// spec 07 R34
#[test]
fn a_removal_cut_short_can_be_ended_or_repaired() {
    let (_folder, root) = first();
    cut(&root, "remove:file 0", true);
    assert_eq!(version(&root).as_deref(), Some("1"));
    assert_eq!(remove(&root).unwrap(), 2);
    assert_eq!(tree(&root.join("emu")), texts(&[("save", "mine")]));
}

/// `present/` was made by the installer of the Windows edition in Python, cut after its fifth rename.
// spec 07 R34
#[test]
fn an_update_the_present_edition_left_is_undone() {
    let (_folder, root) = root();
    let present = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/emulators/store/present");
    for file in files_of(&present) {
        let copy = root.join(relative(&file, &present).unwrap());
        fs::create_dir_all(copy.parent().unwrap()).unwrap();
        fs::copy(file, copy).unwrap();
    }
    let receipt = fs::read_to_string(root.join(".receipts/emu.json")).unwrap();
    assert!(is_unfinished(&root));
    put(&root, V2, "2").unwrap();
    let mut expected = texts(V2);
    expected.insert("save".into(), "mine".into());
    assert_eq!(tree(&root.join("emu")), expected);

    // Its receipt is the one we write, but for the order of nothing and the date.
    let (old, new): (Value, Value) = (
        serde_json::from_str(&receipt).unwrap(),
        serde_json::from_slice(&fs::read(root.join(".receipts/emu.json")).unwrap()).unwrap(),
    );
    let names = |receipt: &Value| receipt.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    assert_eq!(names(&old), names(&new));
    assert_eq!(old["installed_at"].as_str().unwrap().len(), new["installed_at"].as_str().unwrap().len());
}

// spec 07 R34
#[test]
fn a_file_that_cannot_be_moved_rolls_everything_back() {
    let (_folder, root) = first();
    let before = tree(&root.join("emu"));
    // The new version wants a folder where the player has a file.
    write(&root.join("emu"), &[("c", "mine")]);
    let refused = put(&root, V2, "2").unwrap_err().words();
    assert!(refused.starts_with("the new version could not be put in place: "), "{refused}");
    fs::remove_file(root.join("emu/c")).unwrap();
    assert_eq!(tree(&root.join("emu")), before);
    assert_eq!(version(&root).as_deref(), Some("1"));
}

// spec 07 R33
#[test]
fn a_folder_of_the_players_is_never_taken_for_a_file() {
    let broken: Files = &[(".receipts/emu.json", "{broken")];
    let ours: Files = &[(".receipts/emu.json", r#"{"files": ["data"]}"#)];
    for receipt in [&[][..], broken, ours] {
        let (_folder, root) = root();
        write(&root, &[("emu/a.exe", "old"), ("emu/data/game.sav", "mine")]);
        write(&root, receipt);
        let refused = put(&root, &[("a.exe", "2"), ("data", "2")], "2").unwrap_err().words();
        assert_eq!(refused, "there is a folder where the file data goes");
        assert_eq!(tree(&root.join("emu")), texts(&[("a.exe", "old"), ("data/game.sav", "mine")]));
        assert!(!is_unfinished(&root));
    }
}

#[test]
fn a_receipt_that_cannot_be_read_is_not_an_absent_one() {
    let (_folder, root) = first();
    let receipt = root.join(".receipts/emu.json");
    fs::remove_file(&receipt).unwrap();
    // As good as a file another program holds: reading it fails.
    fs::create_dir(&receipt).unwrap();
    assert!(put(&root, V2, "2").unwrap_err().words().contains("could not be read"));
    assert_eq!(fs::read_to_string(root.join("emu/a.exe")).unwrap(), "1");
}

// spec 07 R35
#[test]
fn a_second_install_is_refused_while_one_runs() {
    let (_folder, root) = root();
    let first = Store::open(&root).unwrap();
    assert_eq!(Store::open(&root).err().unwrap().words(), "another install is running");
    drop(first);
    assert!(Store::open(&root).is_ok());
}

// spec 07 R36
#[test]
fn a_pack_cannot_name_a_folder_outside_the_emulators() {
    let (folder, root) = root();
    let store = Store::open(&root).unwrap();
    let outside = folder.path().join("outside");
    fs::create_dir(&outside).unwrap();
    files::link_dir(&root.join("link"), &outside).unwrap();
    for dir in ["..", "../outside", "/etc", "", ".receipts", "link", "link/emu"] {
        let staged = store.staging("emu");
        write(&staged, V1);
        assert!(store.commit("emu", &staged, dir, Origin::default(), &[]).is_err(), "{dir}");
        assert!(store.remove("emu", dir).is_err(), "{dir}");
    }
    assert!(files_of(&outside).is_empty());
}

// spec 07 R36
#[test]
fn a_receipt_that_names_a_file_elsewhere_deletes_nothing() {
    let (folder, root) = first();
    fs::write(folder.path().join("precious"), "x").unwrap();
    write(&root, &[(".receipts/emu.json", r#"{"files": ["../../precious", "a.exe"]}"#)]);
    assert!(remove(&root).is_err());
    assert!(folder.path().join("precious").exists() && root.join("emu/a.exe").exists());
}
