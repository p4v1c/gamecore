//! An installed GameCore and signed releases, for the tests of the update.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use platform::Os;
use serde_json::json;

use super::{
    apply::Pace,
    fetch::signature_of,
    last::{Ending, Last},
};
use crate::{archive, download, fake::FakeSystem, record::Record, release, signature, system::SystemSetup};

pub const QUICK: Pace = Pace {
    goodbye: Duration::ZERO,
    stopping: Duration::from_millis(300),
    answering: Duration::from_millis(600),
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// The player's folder is somewhere else.
    Apart,
    /// An old install: the games are in the program folder.
    DataInRoot,
    /// The same, made by the Python edition, which left no list of its files.
    Former,
}

pub const LAYOUTS: [Layout; 3] = [Layout::Apart, Layout::DataInRoot, Layout::Former];

/// Version 1.0.0, a console that runs, and a player with games.
pub fn installed_pc(folder: &Path, layout: Layout, os: Os) -> FakeSystem {
    let system = reopen(folder, os);
    let root = system.root();
    if layout == Layout::Former {
        for (name, content) in
            [("VERSION", "v1.0.0\n"), ("backend/main.py", "old"), ("frontend/dist/a.js", "old")]
        {
            write(&root.join(name), content);
        }
    } else {
        release::tests::write(&root, os, "v1.0.0");
    }
    // Of nobody: neither the release's nor the player's.
    write(&root.join("notes of the owner.txt"), "do not lose me");
    let data = if layout == Layout::Apart { system.data() } else { root.clone() };
    for (name, content) in [
        ("emu/nes/a.nes", "a game"),
        ("emu/nes/saves/a.srm", "two hundred hours"),
        ("config/apps.json", "{}"),
        ("config/themes/mine/theme.json", "{}"),
        ("assets/logos/nes.png", "a logo"),
        ("bios/ps2.bin", "a bios"),
    ] {
        write(&data.join(name), content);
    }
    fs::create_dir_all(system.state_dir()).unwrap();
    let mut record = Record::open(&system.state_dir()).unwrap();
    let text = |path: PathBuf| path.to_string_lossy().into_owned();
    let settings = json!({"ConsoleUser": "player", "CodeRoot": text(root), "DataRoot": text(data),
        "Port": system.port().to_string(), "ConsoleMode": "1"});
    record.set_settings(settings.as_object().unwrap().clone()).unwrap();
    system
}

/// The same PC after a restart.
pub fn reopen(folder: &Path, os: Os) -> FakeSystem {
    let system = FakeSystem::new(folder, os);
    let record = Record::open(&system.state_dir()).unwrap();
    match record.setting("Port") {
        Some(port) => system.on_port(port.parse().unwrap()),
        None => system,
    }
}

fn write(path: &Path, content: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

/// As stage one leaves it, signed by the development key.
pub fn archive_of(folder: &Path, os: Os, version: &str) -> PathBuf {
    pack(folder, os, &release::tests::files(os, version))
}

pub fn pack(folder: &Path, os: Os, files: &[(String, String)]) -> PathBuf {
    let place = folder.join("download");
    fs::create_dir_all(&place).unwrap();
    let archive = place.join(release::asset(os));
    let files: Vec<_> = files.iter().map(|(name, content)| (name.as_str(), content.as_str())).collect();
    archive::tests::pack(&archive, &files);
    let sum = download::sha256(&archive).unwrap();
    fs::write(signature_of(&archive), signature::sign_for_development(release::asset(os), &sum)).unwrap();
    archive
}

/// Every file under a folder, but for our own working folder.
pub fn every_file(folder: &Path) -> BTreeMap<PathBuf, String> {
    let (mut files, mut folders) = (BTreeMap::new(), vec![folder.to_owned()]);
    while let Some(next) = folders.pop() {
        for entry in fs::read_dir(next).unwrap() {
            let path = entry.unwrap().path();
            if path.ends_with(super::plan::WORK) {
                continue;
            }
            if path.is_dir() {
                folders.push(path);
            } else {
                files.insert(
                    path.strip_prefix(folder).unwrap().to_owned(),
                    String::from_utf8_lossy(&fs::read(&path).unwrap()).into_owned(),
                );
            }
        }
    }
    files
}

/// The program folder and the player's.
pub fn snapshot(system: &FakeSystem) -> BTreeMap<PathBuf, String> {
    let mut files = every_file(&system.root());
    if system.data().is_dir() {
        files.extend(
            every_file(&system.data())
                .into_iter()
                .map(|(name, content)| (Path::new("data").join(name), content)),
        );
    }
    files
}

/// What the program folder must hold after an update of `before` to `version`: the new release whole, nothing
/// of the old one, and everything that belongs to neither, untouched.
pub fn updated(before: &BTreeMap<PathBuf, String>, os: Os, version: &str) -> BTreeMap<PathBuf, String> {
    let ours = ["VERSION", "backend", "bin", "frontend", "release.json", "shell"];
    let is_ours = |path: &Path| ours.iter().any(|name| path.starts_with(name));
    let mut after: BTreeMap<_, _> = before
        .iter()
        .filter(|(path, _)| !is_ours(path))
        .map(|(path, text)| (path.clone(), text.clone()))
        .collect();
    after.extend(
        release::tests::files(os, version).into_iter().map(|(name, content)| (PathBuf::from(name), content)),
    );
    after
}

pub fn ending(system: &FakeSystem) -> Option<Ending> {
    Last::read(&system.state_dir()).map(|last| last.result)
}
