//! The firmware of the console, put in place as Ryujinx does from a menu no pad reaches: every `<id>.nca`
//! becomes `registered/<id>.nca/00`. That folder holds one version at a time.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{self, ErrorKind, Read},
    path::{Path, PathBuf},
};

use platform::files;
use sha2::{Digest, Sha256};

use crate::{bios::Outcome, foundation::errors::Result};

pub const REGISTERED: &str = "bis/system/Contents/registered";

/// `files`: by content id, only read.
pub fn install(
    files: &BTreeMap<String, PathBuf>,
    ryujinx: &Path,
    is_replacing: bool,
) -> Result<(Outcome, String)> {
    let registered = ryujinx.join(REGISTERED);
    let there = installed(&registered)?;
    let new: BTreeSet<String> = files.keys().cloned().collect();
    if there == new && !is_replacing {
        return Ok((Outcome::Same, String::new()));
    }
    // Some pieces of this same one: it was put in place before its copy was over.
    if !there.is_empty() && !is_replacing && !there.is_subset(&new) {
        return Ok((Outcome::Kept, "Another firmware is installed and was left alone.".into()));
    }
    let mut damaged = 0;
    for (id, file) in files {
        damaged += usize::from(!is_whole(id, file)?);
    }
    if damaged > 0 {
        let why = format!("{damaged} of its {} files are damaged. Copy the firmware again.", files.len());
        return Ok((Outcome::Failed, why));
    }
    // On the same disk: the last step is a rename.
    let work = registered.with_file_name("gamecore");
    remove(&work)?;
    let done = stage(files, &work.join("new")).and_then(|()| publish(&registered, &work));
    let cleaned = remove(&work);
    done.and(cleaned)?;
    Ok((if there.is_empty() { Outcome::Filed } else { Outcome::Replaced }, String::new()))
}

/// The content ids in place.
pub fn installed(registered: &Path) -> io::Result<BTreeSet<String>> {
    let entries = match fs::read_dir(registered) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(BTreeSet::new()),
        entries => entries?,
    };
    let id = |entry: fs::DirEntry| {
        let name = entry.file_name().to_string_lossy().to_lowercase();
        name.split('.').next().unwrap_or_default().to_owned()
    };
    entries.map(|entry| entry.map(id)).collect()
}

/// An id is the first half of the SHA-256 of its file.
fn is_whole(id: &str, file: &Path) -> io::Result<bool> {
    let (mut file, mut hash) = (File::open(file)?, Sha256::new());
    let mut part = vec![0; 1 << 20];
    loop {
        let size = file.read(&mut part)?;
        if size == 0 {
            break;
        }
        hash.update(part.get(..size).unwrap_or_default());
    }
    let hash: String = hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(hash.starts_with(&id.to_lowercase()))
}

fn stage(files: &BTreeMap<String, PathBuf>, new: &Path) -> io::Result<()> {
    for (id, file) in files {
        let folder = new.join(format!("{id}.nca"));
        fs::create_dir_all(&folder)?;
        files::copy_file(file, &folder.join("00"))?;
    }
    Ok(())
}

/// `work/new` takes the place of the firmware. The old one is moved, not deleted: when a game holds a file of
/// it, Windows refuses before anything is gone.
fn publish(registered: &Path, work: &Path) -> io::Result<()> {
    let old = work.join("old");
    let has_old = registered.exists();
    if has_old {
        files::replace_file(registered, &old)?;
    }
    files::replace_file(&work.join("new"), registered).inspect_err(|_| {
        if has_old && let Err(error) = files::replace_file(&old, registered) {
            log::error!("switch: the former firmware is not back in its place: {error}");
        }
    })
}

pub fn remove(folder: &Path) -> io::Result<()> {
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        done => done,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pieces of a firmware, by their right ids.
    fn pieces(folder: &Path, contents: &[&str]) -> BTreeMap<String, PathBuf> {
        let mut files = BTreeMap::new();
        for content in contents {
            let id: String =
                Sha256::digest(content).iter().take(16).map(|byte| format!("{byte:02x}")).collect();
            let path = folder.join(format!("{content}.nca"));
            files::write_atomically(&path, content.as_bytes()).unwrap();
            files.insert(id, path);
        }
        files
    }

    #[test]
    fn a_firmware_goes_in_whole_or_not_at_all() {
        let pc = tempfile::tempdir().unwrap();
        let ryujinx = pc.path().join("Ryujinx");
        let registered = ryujinx.join(REGISTERED);
        let install = |files: &BTreeMap<_, _>, is_replacing| install(files, &ryujinx, is_replacing).unwrap();
        let ids = |files: &BTreeMap<String, PathBuf>| files.keys().cloned().collect::<BTreeSet<_>>();

        let part = pieces(pc.path(), &["a"]);
        let first = pieces(pc.path(), &["a", "b"]);
        assert_eq!(install(&part, false).0, Outcome::Filed);
        assert_eq!(install(&first, false).0, Outcome::Replaced, "its copy was not over");
        assert_eq!(install(&first, false).0, Outcome::Same);
        for (id, file) in &first {
            let there = registered.join(format!("{id}.nca/00"));
            assert_eq!(fs::read(there).unwrap(), fs::read(file).unwrap());
        }

        let second = pieces(pc.path(), &["c", "d"]);
        assert_eq!(install(&second, false).0, Outcome::Kept);
        assert_eq!(installed(&registered).unwrap(), ids(&first));
        let (_, path) = second.first_key_value().unwrap();
        let whole = fs::read(path).unwrap();
        files::write_atomically(path, b"damaged").unwrap();
        let (outcome, why) = install(&second, true);
        assert_eq!((outcome, why.starts_with("1 of its 2 files")), (Outcome::Failed, true));
        assert_eq!(installed(&registered).unwrap(), ids(&first));

        files::write_atomically(path, &whole).unwrap();
        assert_eq!(install(&second, true).0, Outcome::Replaced);
        assert_eq!(installed(&registered).unwrap(), ids(&second), "one version at a time");
        assert_eq!(fs::read_dir(registered.parent().unwrap()).unwrap().count(), 1, "nothing is left beside");
    }

    #[test]
    fn the_former_firmware_comes_back_when_the_new_one_cannot_go_in() {
        let pc = tempfile::tempdir().unwrap();
        let (registered, work) = (pc.path().join("registered"), pc.path().join("gamecore"));
        fs::create_dir_all(registered.join("a.nca")).unwrap();
        fs::create_dir_all(&work).unwrap();
        assert!(publish(&registered, &work).is_err(), "there is no new one");
        assert_eq!(installed(&registered).unwrap(), BTreeSet::from(["a".to_owned()]));
    }
}
