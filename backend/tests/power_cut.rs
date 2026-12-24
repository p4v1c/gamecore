//! Cuts the power at every named point of a write, then looks at what is on the disk.
//!
//! The cut is a real end of a real process: this program starts itself again as the victim, which ends at
//! `crash_point(<name>)`. It proves what a killed server leaves. That the disk has really flushed the bytes
//! can only be proved by a real cut.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

use backend::foundation::json_store::{JsonStore, Loaded};
use serde::{Deserialize, Serialize};

/// What `crash_point` ends with.
const CUT: i32 = 99;
const VICTIM: &str = "GAMECORE_TEST_VICTIM";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Hours {
    played: u32,
    // Large enough for a torn write to show.
    padding: String,
}

fn store(folder: &Path) -> JsonStore<Hours> {
    JsonStore::new(folder.join("hours.json"), |_| {})
}

fn write(folder: &Path, played: u32) {
    let padding = played.to_string().repeat(20_000);
    store(folder)
        .change(|hours| {
            *hours = Hours { played, padding };
            Ok(())
        })
        .unwrap();
}

/// Not a test of its own: the process the others cut.
#[test]
fn victim() {
    if let Some(folder) = env::var_os(VICTIM) {
        write(&PathBuf::from(folder), 2);
    }
}

fn write_and_cut(folder: &Path, point: &str) {
    let ended = Command::new(env::current_exe().unwrap())
        .args(["--exact", "victim"])
        .env(VICTIM, folder)
        .env("GAMECORE_CRASH_AT", point)
        .output()
        .unwrap();
    assert_eq!(ended.status.code(), Some(CUT), "the point {point:?} was not met");
}

#[test]
fn a_cut_leaves_the_old_file_or_the_new_one() {
    for (point, played) in [
        ("store:before write", 1),
        ("write:created", 1),
        ("write:written", 1),
        ("write:flushed", 1),
        ("write:renamed", 2),
    ] {
        let folder = tempfile::tempdir().unwrap();
        write(folder.path(), 1);
        write_and_cut(folder.path(), point);
        let Loaded::Good(found) = store(folder.path()).load() else {
            panic!("{point}: the file cannot be read");
        };
        assert_eq!(found.played, played, "{point}");
        // And life goes on.
        write(folder.path(), 3);
        assert_eq!(store(folder.path()).read().played, 3, "{point}");
    }
}

#[test]
fn a_cut_never_loses_a_file_nobody_could_read() {
    for point in ["write:created", "write:renamed", "store:put aside", "store:before write"] {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("hours.json"), "{ torn by hand").unwrap();
        write_and_cut(folder.path(), point);
        let mut texts = fs::read_dir(folder.path())
            .unwrap()
            .map(|entry| fs::read_to_string(entry.unwrap().path()).unwrap());
        assert!(texts.any(|text| text == "{ torn by hand"), "{point}");
    }
}
