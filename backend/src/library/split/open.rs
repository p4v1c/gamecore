//! Whether an emulator of the old tiles is open: it would write its save in the folder the game has left.

use std::{fs, path::Path};

use platform::Os;

use super::plan::{Packs, Split};
use crate::{App, foundation::errors::Result, packs, packs::Install};

/// The programs found open, or that cannot be asked about, for the refusal.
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
    if app.machine.capabilities.system == Os::Linux {
        return Ok(command_lines(Path::new("/proc"), &words));
    }
    let tiles = packs::tiles(app)?;
    let is_old = |id: &str| splits.iter().any(|split| split.old.as_str() == id);
    let programs = tiles.iter().filter(|tile| is_old(tile.id.as_str())).map(|tile| tile.path.clone());
    Ok(programs.filter(|program| may_run(Path::new(program))).collect())
}

/// Windows opens the program of a running process for reading, never for writing. Nothing is written. One this
/// account may not write is refused as well: nobody can tell.
fn may_run(program: &Path) -> bool {
    program.is_file() && fs::File::options().append(true).open(program).is_err()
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

    // spec 02 R68
    #[test]
    fn a_program_that_cannot_be_written_may_be_running() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("Dolphin.exe");
        assert!(!may_run(&program), "an emulator that is not there");
        fs::write(&program, "program").unwrap();
        assert!(!may_run(&program));
        assert_eq!(fs::read(&program).unwrap(), b"program");
        let mut rights = fs::metadata(&program).unwrap().permissions();
        rights.set_readonly(true);
        fs::set_permissions(&program, rights).unwrap();
        assert!(may_run(&program));
    }
}
