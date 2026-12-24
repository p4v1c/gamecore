//! Cuts the power at every point of an update, of a return, and of the repair itself, then starts the PC.
//!
//! The cut is a real end of a real process: these tests start their own program again as the victim, which
//! ends at `crash_point(<name>)`. That a disk has written what was flushed needs a real cut.

use std::{collections::BTreeSet, env, process};

use platform::Os;

use super::{
    super::{apply, testing::*},
    *,
};
use crate::{fake::FakeSystem, release::version_in, update::last::Ending};

const CUT: i32 = 99;
const FOLDER: &str = "GAMECORE_TEST_VICTIM";
const DOES: &str = "GAMECORE_TEST_VICTIM_DOES";
const TO_THE_END: &str = "nowhere";

/// Not a test of its own: the process the others cut.
#[test]
fn victim() {
    let Some(folder) = env::var_os(FOLDER).map(PathBuf::from) else { return };
    let system = reopen(&folder, Os::Linux);
    match env::var(DOES).unwrap().as_str() {
        "update" => {
            let _ = apply::apply(&system, &folder.join("download/gamecore-ota.tar.gz"), &QUICK, &|_| {});
        }
        "update a sick one" => {
            system.behave(|pc| pc.sick.push("v2.0.0".into()));
            let _ = apply::apply(&system, &folder.join("download/gamecore-ota.tar.gz"), &QUICK, &|_| {});
        }
        "roll back" => apply::roll_back(&system, &QUICK, &|_| {}).unwrap(),
        "guard" => guard(&system).unwrap(),
        other => panic!("{other}"),
    }
}

/// Whether the cut was met.
fn cut(folder: &Path, does: &str, point: &str) -> bool {
    let ended = process::Command::new(env::current_exe().unwrap())
        .args(["--exact", "update::guard::tests::victim"])
        .env(FOLDER, folder)
        .env(DOES, does)
        .env("GAMECORE_CRASH_AT", point)
        .output()
        .unwrap();
    match ended.status.code() {
        Some(CUT) => true,
        Some(0) => false,
        other => panic!("{does}, {point}: {other:?} {}", String::from_utf8_lossy(&ended.stdout)),
    }
}

/// Every name a move of these entries passes by.
fn moves(kind: &str, steps: &[&str]) -> Vec<String> {
    let entries = ["VERSION", "backend", "bin", "frontend", "release.json", "shell"];
    steps.iter().flat_map(|step| entries.map(|entry| format!("{kind}:{step} {entry}"))).collect()
}

fn points(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

/// The PC starts: the job runs when it was asked for, then everything must be whole.
fn start_the_pc(folder: &Path, what: &str) -> FakeSystem {
    let system = reopen(folder, Os::Linux);
    if folder.join("guard").exists() {
        guard(&system).unwrap_or_else(|error| panic!("{what}: {error:#}"));
    }
    assert!(!folder.join("guard").exists(), "{what}: the job stays");
    // spec 11 R76: the job repairs, and opens nothing.
    assert!(!system.asked().iter().any(|line| line.starts_with("start")), "{what}");
    system
}

// spec 11 R84, R95, R81
#[test]
fn a_cut_at_any_moment_of_an_update_ends_on_one_whole_version() {
    let mut all = points(&[
        "update:planned",
        "swap:cleared",
        "update:guarded",
        "update:begun",
        "update:stopped",
        "update:swapped",
        "update:refreshed",
        "update:works",
        "update:done",
        "update:said",
        "guard:clean",
    ]);
    all.extend(moves("swap", &["before", "without", "after"]));
    for layout in LAYOUTS {
        let mut met = BTreeSet::new();
        for point in &all {
            let folder = tempfile::tempdir().unwrap();
            let what = format!("{layout:?}, {point}");
            let system = installed_pc(folder.path(), layout, Os::Linux);
            let before = snapshot(&system);
            archive_of(folder.path(), Os::Linux, "v2.0.0");
            if !cut(folder.path(), "update", point) {
                continue;
            }
            met.insert(point.clone());
            let system = start_the_pc(folder.path(), &what);
            let is_new = ["update:done", "update:said", "guard:clean"].contains(&point.as_str());
            let expected = if is_new { updated(&before, Os::Linux, "v2.0.0") } else { before.clone() };
            assert_eq!(snapshot(&system), expected, "{what}");
            // Told on the TV, except where nothing had been asked of the start-up job yet.
            let told = ending(&system);
            if is_new {
                assert_eq!(told, Some(Ending::Installed), "{what}");
            } else {
                assert!(told != Some(Ending::Installed), "{what}");
            }
            // And the update can be done again.
            system.asked();
            let archive = archive_of(folder.path(), Os::Linux, "v2.0.0");
            apply::apply(&system, &archive, &QUICK, &|_| {})
                .unwrap_or_else(|error| panic!("{what}: {error:#}"));
            assert_eq!(snapshot(&system), updated(&before, Os::Linux, "v2.0.0"), "{what}, again");
        }
        // Both layouts have entries only one version holds: no point of this list may be a dead name.
        let absent: Vec<_> = all.iter().filter(|point| !met.contains(*point)).collect();
        let is_known = |point: &&String| point.ends_with(" backend") || layout == Layout::Former;
        assert!(absent.iter().all(is_known), "{layout:?} never met {absent:?}");
        assert!(met.len() >= 20, "{layout:?}: {met:?}");
    }
}

// spec 11 R84, R82
#[test]
fn a_cut_while_the_version_before_comes_back_changes_nothing_to_the_end() {
    let mut all = points(&["update:undone", "update:told"]);
    all.extend(moves("undo", &["without", "after"]));
    for does in ["update a sick one", "roll back"] {
        // Nobody asks to go back to the Python edition.
        let asked = |layout: &Layout| does != "roll back" || *layout != Layout::Former;
        for layout in LAYOUTS.into_iter().filter(asked) {
            let mut met = 0;
            for point in &all {
                let folder = tempfile::tempdir().unwrap();
                let what = format!("{does}, {layout:?}, {point}");
                let system = installed_pc(folder.path(), layout, Os::Linux);
                let before = snapshot(&system);
                archive_of(folder.path(), Os::Linux, "v2.0.0");
                if does == "roll back" {
                    assert!(!cut(folder.path(), "update", TO_THE_END));
                }
                if cut(folder.path(), does, point) {
                    met += 1;
                }
                let system = start_the_pc(folder.path(), &what);
                assert_eq!(snapshot(&system), before, "{what}");
            }
            assert!(met >= 9, "{does}, {layout:?}: only {met} points were met");
        }
    }
}

// spec 11 R84
#[test]
fn a_cut_during_the_repair_is_repaired_too() {
    let mut all = points(&["guard:undone", "guard:said", "guard:clean"]);
    all.extend(moves("undo", &["without", "after"]));
    for layout in LAYOUTS {
        for point in &all {
            let folder = tempfile::tempdir().unwrap();
            let what = format!("{layout:?}, {point}");
            let system = installed_pc(folder.path(), layout, Os::Linux);
            let before = snapshot(&system);
            archive_of(folder.path(), Os::Linux, "v2.0.0");
            assert!(cut(folder.path(), "update", "update:swapped"), "{what}");
            cut(folder.path(), "guard", point);
            let system = start_the_pc(folder.path(), &what);
            assert_eq!(snapshot(&system), before, "{what}");
            assert_eq!(ending(&system), Some(Ending::RolledBack), "{what}");
        }
    }
}

#[test]
fn a_version_lost_from_both_places_is_said_and_the_job_stays() {
    let folder = tempfile::tempdir().unwrap();
    let system = installed_pc(folder.path(), Layout::Apart, Os::Linux);
    archive_of(folder.path(), Os::Linux, "v2.0.0");
    assert!(cut(folder.path(), "update", "swap:without bin"));
    fs::remove_dir_all(system.root().join(".update/previous/bin")).unwrap();
    assert!(guard(&system).unwrap_err().to_string().contains("bin is missing"));
    assert_eq!(ending(&system), Some(Ending::Broken));
    assert!(folder.path().join("guard").exists());
    assert_eq!(version_in(&system.root()).unwrap().as_deref(), Some("v1.0.0"));
}

#[test]
fn an_ordinary_start_of_the_pc_changes_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let system = installed_pc(folder.path(), Layout::DataInRoot, Os::Linux);
    let before = snapshot(&system);
    guard(&system).unwrap();
    assert_eq!((snapshot(&system), system.asked()), (before, vec!["guard off".to_owned()]));
}

// spec 11 R3
#[test]
fn a_plan_that_cannot_be_trusted_moves_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let system = installed_pc(folder.path(), Layout::DataInRoot, Os::Linux);
    let before = snapshot(&system);
    let state = system.state_dir();
    fs::create_dir_all(super::folder(&state)).unwrap();
    for plan in [
        "{ torn".to_owned(),
        format!(
            r#"{{"root": "{}", "port": 1, "from": "a", "to": "b", "phase": "swapping", "old_entries": [],
            "new_entries": ["emu"], "was_open": false}}"#,
            system.root().display()
        ),
    ] {
        fs::write(Plan::path(&state), plan).unwrap();
        assert!(guard(&system).is_err());
        assert_eq!(snapshot(&system), before);
    }
}
