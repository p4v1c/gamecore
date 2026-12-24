//! Files of the system a step writes. The record keeps what each one held, and undoing puts that back.

use std::{
    fs, io,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::Path,
};

use anyhow::{Context, Result};
use platform::files;
use serde_json::Value;

use super::pc::Pc;
use crate::record::Record;

/// A file as it should be.
pub struct Wanted {
    pub path: String,
    pub content: Vec<u8>,
    pub mode: u32,
}

impl Wanted {
    pub fn new(path: &str, content: impl Into<Vec<u8>>) -> Self {
        Self { path: path.to_owned(), content: content.into(), mode: 0o644 }
    }

    pub fn program(path: &str, content: impl Into<Vec<u8>>) -> Self {
        Self { mode: 0o755, ..Self::new(path, content) }
    }

    fn is_there(&self, pc: &Pc) -> bool {
        let file = pc.file(&self.path);
        fs::symlink_metadata(&file).is_ok_and(|found| found.is_file() && found.mode() & 0o7777 == self.mode)
            && fs::read(&file).is_ok_and(|content| content == self.content)
    }
}

impl Pc {
    /// One sentence for each file that differs.
    pub fn differing(&self, files: &[Wanted]) -> Vec<String> {
        files.iter().filter(|file| !file.is_there(self)).map(|file| format!("write {}", file.path)).collect()
    }

    /// Notes what was there, then writes. `true`: something changed.
    pub fn write_all(&self, step: &str, record: &mut Record, files: &[Wanted]) -> Result<bool> {
        let mut is_changed = false;
        for file in files {
            if file.is_there(self) {
                // Ours, of an install without a record of this step: it goes with the others.
                record.note(step, &file.path, before(self, &file.path)?)?;
                continue;
            }
            record.note(step, &file.path, before(self, &file.path)?)?;
            write(&self.file(&file.path), &file.content, file.mode)?;
            is_changed = true;
        }
        Ok(is_changed)
    }

    /// Every file the step noted, as it was. `true`: something changed.
    pub fn put_back(&self, step: &str, record: &Record) -> Result<bool> {
        let mut is_changed = false;
        let noted = record.step(step).into_iter().flatten().filter(|(path, _)| path.starts_with('/'));
        for (path, before) in noted {
            is_changed |= match before.as_str() {
                Some(text) => {
                    write(&self.file(path), text.as_bytes(), 0o644)?;
                    true
                }
                None => remove(&self.file(path))?,
            };
        }
        Ok(is_changed)
    }
}

/// `null`: there was none, or it was ours. Whatever bears our name was written by an edition of GameCore.
fn before(pc: &Pc, path: &str) -> Result<Value> {
    if path.contains("gamecore") {
        return Ok(Value::Null);
    }
    let Some(bytes) = pc.read(path)? else { return Ok(Value::Null) };
    let text = String::from_utf8(bytes).with_context(|| format!("{path} is not a text: it is left alone"))?;
    Ok(text.into())
}

/// A link that is there is replaced, not followed.
pub fn write(path: &Path, content: &[u8], mode: u32) -> Result<()> {
    let written = || -> io::Result<()> {
        fs::create_dir_all(path.parent().unwrap_or(Path::new("/")))?;
        if files::is_link(path) {
            fs::remove_file(path)?;
        }
        // Private from its first byte: some hold a key.
        files::write_atomically_as(path, content, &|file| {
            file.set_permissions(fs::Permissions::from_mode(mode))
        })
    };
    written().with_context(|| path.display().to_string())
}

/// `false`: there was nothing.
pub fn remove(path: &Path) -> Result<bool> {
    match fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).with_context(|| path.display().to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux::testing::pc;

    #[test]
    fn what_was_there_comes_back_and_what_was_not_goes() {
        let (folder, pc, _) = pc();
        let mut record = Record::open(folder.path()).unwrap();
        fs::create_dir_all(pc.file("/etc/caddy")).unwrap();
        fs::write(pc.file("/etc/caddy/Caddyfile"), "mine\n").unwrap();
        fs::create_dir_all(pc.file("/etc/x")).unwrap();
        fs::write(pc.file("/etc/x/gamecore-old"), "of the edition before").unwrap();
        let files = [
            Wanted::new("/etc/caddy/Caddyfile", "GameCore"),
            Wanted { mode: 0o440, ..Wanted::new("/etc/x/new", "a") },
            Wanted::new("/etc/x/gamecore-old", "b"),
        ];
        assert_eq!(pc.differing(&files).len(), 3);
        assert!(pc.write_all("s", &mut record, &files).unwrap());
        assert!(pc.differing(&files).is_empty());
        assert_eq!(fs::metadata(pc.file("/etc/x/new")).unwrap().mode() & 0o777, 0o440);
        // A second install notes nothing of ours.
        assert!(!pc.write_all("s", &mut record, &files).unwrap());
        assert!(pc.put_back("s", &record).unwrap());
        assert_eq!(fs::read_to_string(pc.file("/etc/caddy/Caddyfile")).unwrap(), "mine\n");
        assert_eq!(fs::read_dir(pc.file("/etc/x")).unwrap().count(), 0);
    }

    const VICTIM: &str = "GAMECORE_TEST_WRITTEN";

    /// Not a test of its own: the process the next one cuts.
    #[test]
    fn victim() {
        let Some(path) = std::env::var_os(VICTIM) else { return };
        write(Path::new(&path), b"a program", 0o755).unwrap();
    }

    // Found in a real cut: the programs of root were left with 0600, and the TV with the boot logo.
    #[test]
    fn a_program_has_its_rights_as_soon_as_it_has_its_name() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("gamecore-session");
        let ended = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "linux::written::tests::victim"])
            .env(VICTIM, &path)
            .env("GAMECORE_CRASH_AT", "write:renamed")
            .output()
            .unwrap();
        assert_eq!(ended.status.code(), Some(99));
        assert_eq!(fs::metadata(&path).unwrap().mode() & 0o7777, 0o755);
    }

    #[test]
    fn a_link_is_replaced_and_what_it_leads_to_is_not_written() {
        let (folder, pc, _) = pc();
        let mut record = Record::open(folder.path()).unwrap();
        fs::create_dir_all(pc.file("/etc")).unwrap();
        fs::write(pc.file("/etc/passwd"), "root").unwrap();
        std::os::unix::fs::symlink(pc.file("/etc/passwd"), pc.file("/etc/gamecore")).unwrap();
        pc.write_all("s", &mut record, &[Wanted::new("/etc/gamecore", "x")]).unwrap();
        assert_eq!(fs::read_to_string(pc.file("/etc/passwd")).unwrap(), "root");
        assert!(!files::is_link(&pc.file("/etc/gamecore")));
    }
}
