//! The Python that runs the addons, since Windows has none: in the player's folder, once, only on a PC that has
//! an addon.

use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, bail};

use super::{
    fetch::{Source, Workshop},
    win32::processes,
};
use crate::{
    command::{command, run},
    copy::copy_missing,
    system::Said,
    update::plan,
};

const VERSION: &str = "3.12.10";
/// CPython as python.org gives it to NuGet: whole, and nothing to install.
const SOURCE: Source = Source {
    url: "https://api.nuget.org/v3-flatcontainer/python/3.12.10/python.3.12.10.nupkg",
    sha512: "bbda4dcf688a94211b62d50968a91b38f305d0b8d1ecd90269f74a86f8a0a4fcebb7ca162a0753a47691eb3df0c964009bd3d8194c6fd19afae8d5fd01e1cc0f",
};
/// Written last: a copy that was cut has none.
const STAMP: &str = "gamecore-python.txt";

fn folder(data: &Path) -> PathBuf {
    data.join(r"addons\_python")
}

fn is_ready(folder: &Path) -> bool {
    let is_whole = |name| folder.join(name).is_file();
    fs::read_to_string(folder.join(STAMP)).is_ok_and(|text| text.trim() == VERSION)
        && is_whole("python.exe")
        && is_whole("pythonw.exe")
}

fn runs(folder: &Path) -> bool {
    let folder = folder.to_string_lossy().to_lowercase() + "\\";
    processes::all()
        .unwrap_or_default()
        .iter()
        .any(|process| process.program.to_string_lossy().to_lowercase().starts_with(&folder))
}

/// `refresh`: one of another version may be replaced, as long as no addon runs from it.
pub fn for_addons(data: &Path, refresh: bool) -> Result<PathBuf> {
    let folder = folder(data);
    let program = folder.join("python.exe");
    if is_ready(&folder) || (program.is_file() && (!refresh || runs(&folder)) && starts(&program)) {
        return Ok(program);
    }
    let workshop = Workshop::new("python.new")?;
    let say = |said| {
        if let Said::Line(text) = said {
            println!("[gamecore-addon] {text}");
        }
    };
    let unpacked = workshop.bring(&SOURCE, &say)?.join("tools");
    // Beside, then in its place: a cut leaves the one before, or a whole new one.
    let beside = folder.with_file_name("_python.new");
    plan::remove(&beside)?;
    fs::create_dir_all(&beside)?;
    copy_missing(&unpacked, &beside)?;
    if !starts(&beside.join("python.exe")) {
        bail!("Python {VERSION} does not start on this PC");
    }
    fs::write(beside.join(STAMP), VERSION)?;
    plan::remove(&folder)?;
    fs::rename(&beside, &folder).with_context(|| folder.display().to_string())?;
    Ok(program)
}

fn starts(program: &Path) -> bool {
    let asked = || -> Result<bool> {
        // Alone: it reads no folder of the player.
        let answer = run(command(program)?.args(["-I", "-c", "0"]), Duration::from_secs(120), &mut |_| {})?;
        Ok(answer.is_success())
    };
    asked().unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_that_was_cut_is_not_ready() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["python.exe", "pythonw.exe"] {
            fs::write(folder.path().join(name), "").unwrap();
        }
        assert!(!is_ready(folder.path()));
        fs::write(folder.path().join(STAMP), "3.11.0").unwrap();
        assert!(!is_ready(folder.path()));
        fs::write(folder.path().join(STAMP), format!("{VERSION}\n")).unwrap();
        assert!(is_ready(folder.path()));
    }
}
