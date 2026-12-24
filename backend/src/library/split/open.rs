//! Whether an emulator of the old tiles is open: it would write its save in the folder the game has left.

use std::{fs, path::Path};

use super::plan::{Packs, Split};
use crate::{App, foundation::errors::Result, packs, packs::Install};

/// The programs found open, for the refusal.
pub fn emulators(app: &App, splits: &[Split], packs: &Packs) -> Result<Vec<String>> {
    let mut words = Vec::new();
    for pack in splits.iter().filter_map(|split| packs.get(&split.owner)) {
        if let Some(Install::Flatpak { app_ids }) = &pack.install {
            words.extend(app_ids.clone());
        }
        let native = pack.launch.as_ref().and_then(|launch| launch.prefer_if_present.as_ref());
        words.extend(
            native.and_then(|native| Path::new(&native.path).file_name()?.to_str().map(str::to_owned)),
        );
    }
    let mut open = command_lines(Path::new("/proc"), &words);
    // Windows has no `/proc`, but holds the file of a running program.
    for tile in packs::tiles(app)?.iter() {
        let is_old = splits.iter().any(|split| split.old.as_str() == tile.id.as_str());
        if is_old && app.machine.programs.is_being_written(Path::new(&tile.path)) {
            open.push(tile.path.clone());
        }
    }
    Ok(open)
}

fn command_lines(processes: &Path, words: &[String]) -> Vec<String> {
    let entries = fs::read_dir(processes).into_iter().flatten().flatten();
    entries
        .filter_map(|entry| fs::read(entry.path().join("cmdline")).ok())
        .map(|line| String::from_utf8_lossy(&line).replace('\0', " ").trim().to_owned())
        .filter(|line| {
            words.iter().any(|word| line.contains(word.as_str())) && !line.contains("split-systems")
        })
        .collect()
}

/// Files moved by root could not be written by the player any more. Linux only: Windows has no such file.
pub fn is_root() -> bool {
    let status = fs::read_to_string("/proc/self/status").unwrap_or_default();
    let user = status.lines().find_map(|line| line.strip_prefix("Uid:"));
    user.and_then(|ids| ids.split_whitespace().nth(1)) == Some("0")
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 02 R68
    #[test]
    fn an_open_emulator_is_found_by_its_command() {
        let processes = tempfile::tempdir().unwrap();
        for (id, line) in
            [("10", "bwrap\0io.mgba.mGBA\0Red.gb\0"), ("11", "zsh\0"), ("12", "x split-systems mGBA")]
        {
            fs::create_dir(processes.path().join(id)).unwrap();
            fs::write(processes.path().join(id).join("cmdline"), line).unwrap();
        }
        assert_eq!(command_lines(processes.path(), &["mGBA".to_owned()]), ["bwrap io.mgba.mGBA Red.gb"]);
        assert!(command_lines(&processes.path().join("absent"), &["mGBA".to_owned()]).is_empty());
    }
}
