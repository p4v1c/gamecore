//! Programs we bring from their maker: at one version, checked against the sum written here.

use std::{
    fmt::Write,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha512};

use crate::{archive, download, system::Say, windows::folders};

/// More than any of them, by far.
const MAX_BYTES: u64 = 300_000_000;

pub struct Source {
    pub url: &'static str,
    pub sha512: &'static str,
}

/// A folder of the state that administrators alone write in, gone with this value: what is unpacked there is
/// run with every right, and anybody may write in the temporary one of Windows.
pub struct Workshop(PathBuf);

impl Workshop {
    pub fn new(name: &str) -> Result<Self> {
        let folder = super::state_dir().join(name);
        let workshop = Self(folder);
        workshop.empty()?;
        folders::protect(&workshop.0, false)?;
        Ok(workshop)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    fn empty(&self) -> Result<()> {
        match fs::remove_dir_all(&self.0) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                Err(error).with_context(|| self.0.display().to_string())
            }
            _ => Ok(()),
        }
    }

    /// Where the archive was unpacked.
    pub fn bring(&self, source: &Source, say: Say) -> Result<PathBuf> {
        // Also for the packages of NuGet, which are zips under another name.
        let archive = self.0.join("download.zip");
        download::to_file(source.url, &archive, MAX_BYTES, say)?;
        let found = sha512(&archive)?;
        if found != source.sha512 {
            bail!("{} is not the file it should be (SHA-512 {found})", source.url);
        }
        let unpacked = self.0.join("unpacked");
        archive::unpack(&archive, &unpacked, 0, MAX_BYTES)?;
        Ok(unpacked)
    }
}

impl Drop for Workshop {
    fn drop(&mut self) {
        let _ = self.empty();
    }
}

fn sha512(path: &Path) -> Result<String> {
    let mut file = fs::File::open(path).with_context(|| path.display().to_string())?;
    let (mut hash, mut chunk) = (Sha512::new(), vec![0; 1 << 20]);
    loop {
        let read = file.read(&mut chunk)?;
        let Some(bytes) = chunk.get(..read).filter(|bytes| !bytes.is_empty()) else { break };
        hash.update(bytes);
    }
    Ok(hash.finalize().iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sum_is_the_one_the_makers_publish() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("abc");
        fs::write(&path, "abc").unwrap();
        assert!(sha512(&path).unwrap().starts_with("ddaf35a193617abacc417349ae204131"));
    }
}
