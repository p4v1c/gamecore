//! Folders as somebody typed them, by the rules of the system they are for. Text only: the rules of Windows
//! are tested on Linux too.

use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use platform::Os;

/// A full path without a detour. On Windows without the quotes "Copy as path" adds.
pub fn parse(os: Os, key: &str, text: &str) -> Result<PathBuf> {
    let text = match os {
        Os::Linux => text.to_owned(),
        Os::Windows => text.trim().trim_matches('"').replace('/', "\\"),
    };
    let is_full = match os {
        Os::Linux => text.starts_with('/'),
        Os::Windows => matches!(text.as_bytes(), [drive, b':', b'\\', ..] if drive.is_ascii_alphabetic()),
    };
    if !is_full {
        bail!("{key} must be a full path, not '{text}'");
    }
    if text.split(separator(os)).any(|part| part == "." || part == "..") {
        bail!("{key} must not hold . or .. ('{text}')");
    }
    Ok(PathBuf::from(text))
}

/// The same for the program's folder or the player's.
pub fn parse_root(os: Os, key: &str, text: &str) -> Result<PathBuf> {
    let path = parse(os, key, text)?;
    let text = path.to_string_lossy();
    match os {
        Os::Linux => {
            if text == "/" {
                bail!("{key} must not be /, the whole system");
            }
            if text.ends_with('/') {
                bail!("{key} must not end with / ('{text}')");
            }
            // They land without quotes in the units of systemd.
            if !text.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"_/.@+-".contains(&byte)) {
                bail!("{key} '{text}' holds a character a systemd unit cannot carry");
            }
            Ok(path)
        }
        Os::Windows => {
            let clean = text.trim_end_matches('\\');
            if clean.len() < 3 {
                bail!("{key} must be a folder, not the whole drive {text}");
            }
            if clean.get(2..).is_some_and(|rest| rest.contains([':', '"', '<', '>', '|', '?', '*'])) {
                bail!("{key} '{text}' holds a character Windows does not take in a path");
            }
            Ok(PathBuf::from(clean))
        }
    }
}

fn separator(os: Os) -> char {
    match os {
        Os::Linux => '/',
        Os::Windows => '\\',
    }
}

/// Ends with a separator, so that `/opt/GameCore2` is not inside `/opt/GameCore`.
fn comparable(os: Os, path: &Path) -> String {
    let text = path.to_string_lossy();
    match os {
        Os::Linux => format!("{}/", text.trim_end_matches('/')),
        Os::Windows => format!("{}\\", text.replace('/', "\\").trim_end_matches('\\').to_lowercase()),
    }
}

/// Also true for the folder itself.
pub fn is_inside(os: Os, inner: &Path, outer: &Path) -> bool {
    comparable(os, inner).starts_with(&comparable(os, outer))
}

pub fn is_same(os: Os, a: &Path, b: &Path) -> bool {
    comparable(os, a) == comparable(os, b)
}

/// Where a new install on Windows puts the games: beside Documents when OneDrive holds it, or every game would
/// be uploaded.
pub fn data_root_of_a_new_install(documents: &str, profile: &str) -> String {
    let is_synced = documents.split('\\').any(|part| {
        let part = part.to_lowercase();
        part == "onedrive" || part.starts_with("onedrive - ")
    });
    format!("{}\\GameCore", if is_synced { profile } else { documents }.trim_end_matches('\\'))
}
