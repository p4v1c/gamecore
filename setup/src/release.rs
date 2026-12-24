//! What a release is made of. Built by the `release` job, read here before a byte of it is trusted.
//!
//! The archive is flat. `release.json` lists the names at its top: they are all an update ever moves.

use std::{collections::BTreeSet, fs, io, path::Path};

use anyhow::{Context, Result, bail};
use platform::Os;
use serde::{Deserialize, Serialize};

pub const VERSION: &str = "VERSION";
pub const MANIFEST: &str = "release.json";

/// Owned by the player when the data is in the program folder. No release may bear one of these names, or an
/// update would take the games away with the version before.
pub const OF_THE_PLAYER: [&str; 11] = [
    "addons",
    "assets",
    "bios",
    "catalog-ota",
    "config",
    "emu",
    "emulators",
    "lib",
    "logs",
    "ports",
    "volumes",
];

/// What the Python editions put in the program folder. They left no list.
const FORMER_ENTRIES: [&str; 24] = [
    ".editorconfig",
    ".gitattributes",
    ".github",
    ".gitignore",
    ".venv",
    "CHANGELOG.md",
    "CONTRIBUTING.md",
    "LICENSE",
    "README.md",
    "VERSION",
    "backend",
    "caddy",
    "catalog",
    "distribution",
    "docs",
    "electron",
    "frontend",
    "install",
    "node_modules",
    "pyproject.toml",
    "pytest.ini",
    "python",
    "scripts",
    "update",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub version: String,
    pub system: String,
    /// Names at the top of the archive, all of them.
    pub entries: BTreeSet<String>,
    /// The oldest version that can read what this one writes in the player's folder. Absent: the one before
    /// can, and the update may be undone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oldest_reader: Option<String>,
}

pub fn system_name(os: Os) -> &'static str {
    match os {
        Os::Linux => "linux",
        Os::Windows => "windows",
    }
}

/// The names installed versions ask for: they can never change.
pub fn asset(os: Os) -> &'static str {
    match os {
        Os::Linux => "gamecore-ota.tar.gz",
        Os::Windows => "gamecore-ota.zip",
    }
}

/// `bin/gamecore` as this system names it.
pub fn program(os: Os, name: &str) -> String {
    match os {
        Os::Linux => format!("bin/{name}"),
        Os::Windows => format!("bin/{name}.exe"),
    }
}

pub fn shell(os: Os) -> &'static str {
    match os {
        Os::Linux => "shell/GameCore",
        Os::Windows => "shell/GameCore.exe",
    }
}

/// The first three numbers of a tag. One nobody can read is older than all.
pub fn version_key(tag: &str) -> [u64; 3] {
    let mut numbers = tag.split(|letter: char| !letter.is_ascii_digit()).filter(|digits| !digits.is_empty());
    [(); 3].map(|()| numbers.next().and_then(|digits| digits.parse().ok()).unwrap_or(0))
}

/// `None`: GameCore is not in this folder.
pub fn version_in(root: &Path) -> Result<Option<String>> {
    read(&root.join(VERSION)).map(|text| text.map(|text| text.trim().to_owned()))
}

/// The names the version in this folder put there: also some that are not there.
pub fn entries_in(root: &Path) -> Result<BTreeSet<String>> {
    if let Some(text) = read(&root.join(MANIFEST))? {
        let manifest: Manifest = parse(&text, root)?;
        return Ok(manifest.entries);
    }
    let is_former = version_in(root)?.is_some();
    Ok(FORMER_ENTRIES.iter().filter(|_| is_former).map(|name| (*name).to_owned()).collect())
}

fn read(path: &Path) -> Result<Option<String>> {
    match fs::read_to_string(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        text => text.map(Some).with_context(|| path.display().to_string()),
    }
}

fn parse(text: &str, root: &Path) -> Result<Manifest> {
    let manifest: Manifest =
        serde_json::from_str(text).with_context(|| format!("{MANIFEST} of {}", root.display()))?;
    if let Some(name) = manifest.entries.iter().find(|name| !is_entry_name(name)) {
        bail!("{MANIFEST} of {} names '{name}', which no release may hold", root.display());
    }
    Ok(manifest)
}

/// One name, not a path, and not one of the player's folders whatever its case.
pub fn is_entry_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    !name.is_empty()
        && !name.contains(['/', '\\', ':', '\0'])
        && !lower.starts_with(".update")
        && ![".", ".."].contains(&name)
        && !OF_THE_PLAYER.contains(&lower.as_str())
}

/// Whether `tree` is a whole release for this system. `tag`: the version it must be.
pub fn check(tree: &Path, os: Os, tag: Option<&str>) -> Result<Manifest> {
    let shell_folder = shell(os);
    let mut needed = vec![
        VERSION.to_owned(),
        MANIFEST.to_owned(),
        program(os, "gamecore"),
        program(os, "gamecore-setup"),
        program(os, "gamecore-session"),
        shell_folder.to_owned(),
        "frontend/dist/index.html".to_owned(),
    ];
    if os == Os::Linux {
        needed.push(program(os, "gamecore-helper"));
    }
    let missing: Vec<_> =
        needed.iter().filter(|name| !tree.join(name).is_file()).map(String::as_str).collect();
    if !missing.is_empty() {
        bail!("the release is incomplete, missing: {}", missing.join(", "));
    }
    let manifest = parse(&read(&tree.join(MANIFEST))?.unwrap_or_default(), tree)?;
    if manifest.system != system_name(os) {
        bail!("this release is for {}", manifest.system);
    }
    let version = version_in(tree)?.unwrap_or_default();
    if version != manifest.version || tag.is_some_and(|tag| tag != version) {
        bail!("the archive says {version}, the release says {}", tag.unwrap_or(&manifest.version));
    }
    let mut there = BTreeSet::new();
    for entry in fs::read_dir(tree)? {
        there.insert(entry?.file_name().to_string_lossy().into_owned());
    }
    if there != manifest.entries {
        let wrong: Vec<_> = there.symmetric_difference(&manifest.entries).map(String::as_str).collect();
        bail!("{MANIFEST} and the archive differ on {}", wrong.join(", "));
    }
    Ok(manifest)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The files of a small whole release.
    pub fn files(os: Os, version: &str) -> Vec<(String, String)> {
        let entries = ["VERSION", "bin", "frontend", "release.json", "shell"];
        let manifest = Manifest {
            version: version.to_owned(),
            system: system_name(os).to_owned(),
            entries: entries.into_iter().map(str::to_owned).collect(),
            oldest_reader: None,
        };
        let mut files = vec![
            (VERSION.to_owned(), format!("{version}\n")),
            (MANIFEST.to_owned(), serde_json::to_string(&manifest).unwrap()),
        ];
        let mut programs = vec!["gamecore", "gamecore-setup", "gamecore-session"];
        if os == Os::Linux {
            programs.push("gamecore-helper");
        }
        let programs = programs.into_iter().map(|name| program(os, name));
        for name in programs.into_iter().chain([shell(os).to_owned(), "frontend/dist/index.html".to_owned()])
        {
            files.push((name, format!("{version} program")));
        }
        files
    }

    pub fn write(tree: &Path, os: Os, version: &str) {
        for (name, content) in files(os, version) {
            let path = tree.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
    }

    // spec 11 R89
    #[test]
    fn only_a_whole_release_of_this_system_and_version_is_accepted() {
        for os in [Os::Linux, Os::Windows] {
            let folder = tempfile::tempdir().unwrap();
            let tree = folder.path();
            write(tree, os, "v2.0.0");
            check(tree, os, Some("v2.0.0")).unwrap();
            assert!(check(tree, os, Some("v2.0.1")).unwrap_err().to_string().contains("says v2.0.0"));
            let other = if os == Os::Linux { Os::Windows } else { Os::Linux };
            assert!(check(tree, other, None).is_err());
            fs::write(tree.join("extra"), "").unwrap();
            assert!(check(tree, os, None).unwrap_err().to_string().contains("extra"));
            fs::remove_file(tree.join("extra")).unwrap();
            fs::remove_file(tree.join("frontend/dist/index.html")).unwrap();
            assert!(check(tree, os, None).unwrap_err().to_string().contains("index.html"));
        }
    }

    // spec 11 R95
    #[test]
    fn no_release_may_hold_a_folder_of_the_player() {
        for name in ["emu", "Config", "BIOS", "assets", "", "..", "a/b", ".update", "a:b"] {
            assert!(!is_entry_name(name), "{name}");
        }
        assert!(["bin", "catalog", "VERSION", ".venv"].into_iter().chain(FORMER_ENTRIES).all(is_entry_name));
    }

    #[test]
    fn versions_are_compared_by_their_three_numbers() {
        assert!(version_key("v1.10.0") > version_key("v1.9.9"));
        assert_eq!(version_key("v2.1.0-rc1"), [2, 1, 0]);
        assert_eq!(version_key("nightly"), [0, 0, 0]);
        assert_eq!(version_key("v99999999999999999999.1"), [0, 1, 0]);
    }
}
