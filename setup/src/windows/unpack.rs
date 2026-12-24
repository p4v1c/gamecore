//! `GameCore-Setup.exe`: this very program with the release glued behind it. The first thing anybody runs.

use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    os::windows::process::CommandExt,
    path::Path,
    process::ExitCode,
    time::Duration,
};

use anyhow::{Context, Result, bail};

use super::{
    fetch::Workshop,
    folders, running, state_dir,
    win32::{
        shell::{close_console, run_as_administrator, tell},
        token::is_administrator,
    },
};
use crate::{archive, command::command, server::wait};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const MAX_BYTES: u64 = 4_000_000_000;
/// A zip ends with this mark, then 18 bytes and a comment of 64 kB at most.
const END_MARK: &[u8] = b"PK\x05\x06";
const END_ROOM: u64 = 22 + 65_535;

/// `None`: no release is behind this program, which is then an ordinary `gamecore-setup`. To be called when it
/// was started without a word.
pub fn run_from_the_installer() -> Option<ExitCode> {
    let own = std::env::current_exe().ok()?;
    if !ends_with_a_zip(&own).unwrap_or(false) {
        return None;
    }
    Some(match install_from(&own) {
        Ok(code) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        Err(error) => {
            // The window of the console goes with this program.
            tell(&format!("GameCore was not installed: {error:#}"));
            ExitCode::FAILURE
        }
    })
}

fn ends_with_a_zip(program: &Path) -> std::io::Result<bool> {
    let mut file = File::open(program)?;
    let size = file.metadata()?.len();
    file.seek(SeekFrom::Start(size.saturating_sub(END_ROOM)))?;
    let mut end = Vec::new();
    file.read_to_end(&mut end)?;
    Ok(end.windows(END_MARK.len()).any(|bytes| bytes == END_MARK))
}

fn install_from(own: &Path) -> Result<u32> {
    if !is_administrator() {
        // Empty, and it waits as long as the installer runs: it came in front of the wizard, which then heard
        // no pad.
        close_console();
        return run_as_administrator(own, "");
    }
    println!("GameCore is being unpacked. The installer opens in a moment.");
    folders::prepare_state(&state_dir())?;
    let workshop = Workshop::new("installer")?;
    // The unpacker looks at the end of the name; what is before a zip does not disturb it.
    let archive = workshop.path().join("release.zip");
    fs::copy(own, &archive).with_context(|| archive.display().to_string())?;
    let release = workshop.path().join("release");
    archive::unpack(&archive, &release, 0, MAX_BYTES)?;
    fs::remove_file(&archive)?;
    let mut wizard = command(&release.join(r"bin\gamecore-setup.exe"))?;
    // It stood over the wizard.
    close_console();
    let done = wizard.arg("wizard").current_dir(state_dir()).creation_flags(CREATE_NO_WINDOW).output()?;
    // The window that showed it may take a moment to go. One that never answered stays over the whole screen,
    // and over what is told below.
    if !wait(Duration::from_secs(10), || !release.exists() || fs::remove_dir_all(&release).is_ok()) {
        running::end_all(&release)?;
    }
    if !done.status.success() {
        bail!("{}", String::from_utf8_lossy(&done.stderr).trim());
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_release_behind_the_program_is_seen_and_read() {
        let folder = tempfile::tempdir().unwrap();
        let (zip, program) = (folder.path().join("a.zip"), folder.path().join("setup.exe"));
        archive::tests::pack(&zip, &[("bin/a.txt", "inside")]);
        fs::write(&program, "MZ and the rest of a program").unwrap();
        assert!(!ends_with_a_zip(&program).unwrap());
        let mut glued = fs::read(&program).unwrap();
        glued.extend(fs::read(&zip).unwrap());
        fs::write(&program, &glued).unwrap();
        assert!(ends_with_a_zip(&program).unwrap());
        let copy = folder.path().join("release.zip");
        fs::copy(&program, &copy).unwrap();
        archive::unpack(&copy, &folder.path().join("out"), 0, MAX_BYTES).unwrap();
        assert_eq!(fs::read_to_string(folder.path().join(r"out\bin\a.txt")).unwrap(), "inside");
    }
}
