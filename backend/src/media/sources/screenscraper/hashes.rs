//! The digests that name a dump whatever its file is called.

use std::{fs::File, io::Read, path::Path};

use md5::{Digest, Md5};
use sha1::Sha1;

use crate::foundation::text;

/// Reading more would keep the disk busy for minutes.
const MOST: u64 = 384 << 20;
/// Compressed or made of tracks, so that no list knows its digest. A `.zip` is sent as it is.
const CONTAINERS: [&str; 14] = [
    ".chd",
    ".rvz",
    ".cso",
    ".zso",
    ".wbfs",
    ".gcz",
    ".wia",
    ".pbp",
    ".ecm",
    ".7z",
    ".rar",
    ".squashfs",
    ".nsz",
    ".xcz",
];
/// These say what to start; they are no dump.
const SHORTCUTS: [&str; 3] = [".url", ".lnk", ".lutris"];

/// In lower case hex.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hashes {
    pub crc: String,
    pub md5: String,
    pub sha1: String,
    pub size: String,
}

/// `None` for what has no useful digest.
pub fn of(rom: &Path) -> Option<Hashes> {
    let found = rom.metadata().ok().filter(std::fs::Metadata::is_file)?;
    let suffix = text::suffix(&rom.file_name()?.to_string_lossy()).to_lowercase();
    let suffix = suffix.as_str();
    if found.len() > MOST || CONTAINERS.contains(&suffix) || SHORTCUTS.contains(&suffix) {
        return None;
    }
    match read(rom) {
        Ok(hashes) => Some(hashes),
        Err(error) => {
            log::debug!("no digest of {}: {error}", rom.display());
            None
        }
    }
}

fn read(rom: &Path) -> std::io::Result<Hashes> {
    let (mut crc, mut md5, mut sha1) = (crc32fast::Hasher::new(), Md5::new(), Sha1::new());
    // It may grow while it is read.
    let mut file = File::open(rom)?.take(MOST);
    let mut chunk = vec![0; 1 << 20];
    let mut size = 0;
    loop {
        let read = file.read(&mut chunk)?;
        let Some(bytes) = chunk.get(..read).filter(|bytes| !bytes.is_empty()) else { break };
        crc.update(bytes);
        md5.update(bytes);
        sha1.update(bytes);
        size += read as u64;
    }
    let hex = |bytes: &[u8]| bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(Hashes {
        crc: format!("{:08x}", crc.finalize()),
        md5: hex(&md5.finalize()),
        sha1: hex(&sha1.finalize()),
        size: size.to_string(),
    })
}
