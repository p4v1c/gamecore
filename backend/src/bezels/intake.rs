//! Bezels that come in: one picture from a person, or the pack an addon has downloaded.

use std::{
    fs,
    path::{Path, PathBuf},
};

use axum::http::StatusCode;
use platform::files;
use serde::Serialize;

use super::{cascade::name_of, hole::Hole};
use crate::{
    App,
    foundation::{Error, SystemId, errors::Result, text},
};

pub const MOST_BYTES: usize = 10 * 1024 * 1024;
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

#[derive(Serialize)]
pub struct Received {
    ok: bool,
    path: PathBuf,
    size: usize,
    /// What was understood: one that is not the expected shape is otherwise seen in the game only.
    hole: Hole,
}

#[derive(Serialize)]
pub struct Installed {
    system_id: SystemId,
    installed: usize,
    skipped: usize,
}

/// Publishes a picture, or leaves the present one as it is. Blocks.
pub fn receive(png: PathBuf, bytes: &[u8]) -> Result<Received> {
    if bytes.is_empty() {
        return Err(Error::bad_request("Empty file"));
    }
    if !bytes.starts_with(PNG) {
        return Err(Error::bad_request("File content is not a PNG image"));
    }
    if bytes.len() > MOST_BYTES {
        return Err(too_large());
    }
    // Without a hole it is a wall in front of the game, which looks like an emulator that does not start.
    let hole = Hole::in_png(bytes).ok_or_else(|| {
        Error::invalid(
            "A bezel needs a transparent area for the game to show through, and this image has none the \
             decoder can read. Save it as a PNG with an alpha channel — JPEG cannot carry one at all.",
        )
    })?;
    files::write_atomically(&png, bytes)?;
    Ok(Received { ok: true, path: png, size: bytes.len(), hole })
}

pub fn too_large() -> Error {
    Error::refused(StatusCode::PAYLOAD_TOO_LARGE, "Overlay exceeds 10 MB limit")
}

/// Copies the pictures of a downloaded pack to where the cascade looks. Those already there stay, but for the
/// same names.
///
/// Only from the addons' folder: the pictures are served to the network, and this must not become a way to
/// read any file of the PC. Blocks.
pub fn install_pack(app: &App, system: &SystemId, source: &Path, into: &Path) -> Result<Installed> {
    let inside = || {
        let source = source.canonicalize().ok()?;
        source.starts_with(app.paths.addons().canonicalize().ok()?).then_some(source)
    };
    let source =
        inside().ok_or_else(|| Error::bad_request("A pack is installed from an addon's own directory"))?;
    if !source.is_dir() {
        return Err(Error::bad_request("Not a directory"));
    }
    fs::create_dir_all(into)?;
    if let Err(error) = files::remove_leftovers(into) {
        log::debug!("{} is not tidied: {error}", into.display());
    }
    let (mut installed, mut skipped) = (0, 0);
    for entry in fs::read_dir(&source)? {
        let file = entry?.path();
        let copied = is_bezel(&file) && copy(&file, into);
        *(if copied { &mut installed } else { &mut skipped }) += 1;
    }
    log::info!("{installed} bezels installed for {system}, {skipped} files left out");
    Ok(Installed { system_id: system.clone(), installed, skipped })
}

/// A link leads back out of the folder that was just checked.
fn is_bezel(file: &Path) -> bool {
    let found = file.symlink_metadata();
    text::suffix(&name_of(file)).eq_ignore_ascii_case(".png")
        && found.is_ok_and(|found| found.is_file() && found.len() <= MOST_BYTES as u64)
}

fn copy(file: &Path, into: &Path) -> bool {
    let target = into.join(name_of(file));
    let copied = fs::read(file).and_then(|bytes| files::write_atomically(&target, &bytes));
    copied.inspect_err(|error| log::warn!("{} is not installed: {error}", target.display())).is_ok()
}
