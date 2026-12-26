//! Linux: the account of a Stremio opened before the relay is stored under another address. It is copied once,
//! so that nobody signs in again.

use std::{fs, io, path::Path, path::PathBuf};

use platform::files;
use rusqlite::{Connection, OpenFlags, types::ValueRef};
use serde_json::Value;

const STORAGE: &str = ".var/app/com.stremio.Stremio/data/stremio/storage";
const FORMER: u16 = 11470;
const OURS: u16 = 8098;
const FILE: &str = "LocalStorage/localstorage.sqlite3";

/// Whether there was one to bring. Stremio must be closed.
pub fn bring_account(home: &Path) -> anyhow::Result<bool> {
    let storage = home.join(STORAGE);
    let of = |port| folder_of(&storage, port).map(|folder| folder.join(FILE)).filter(|file| file.is_file());
    // Ours is there from the second start on: its folder has a name only Stremio can make.
    let (Some(from), Some(to)) = (of(FORMER), of(OURS)) else { return Ok(false) };
    let backup = to.with_extension("sqlite3.bak");
    // Brought once: a player who signed out since stays out.
    if backup.exists() || !is_signed_in(&from) || is_signed_in(&to) {
        return Ok(false);
    }
    let copy = to.with_extension("sqlite3.new");
    files::remove_or_empty(&copy)?;
    copy_whole(&from, &copy)?;
    let kept = to.with_extension("sqlite3.bak-new");
    files::remove_or_empty(&kept)?;
    copy_whole(&to, &kept)?;
    // They belong to the file that goes.
    for log in ["sqlite3-wal", "sqlite3-shm"] {
        files::remove_or_empty(&to.with_extension(log))?;
    }
    files::replace_file(&copy, &to)?;
    // Last: it also says that the account was brought, which a power cut before this would make untrue.
    files::replace_file(&kept, &backup)?;
    Ok(true)
}

/// Not the file as it is: the latest writes may still be in the log beside it.
fn copy_whole(from: &Path, to: &Path) -> anyhow::Result<()> {
    open(from)?.execute("VACUUM INTO ?", [to.to_string_lossy()])?;
    Ok(())
}

fn open(path: &Path) -> rusqlite::Result<Connection> {
    Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
}

/// The one whose file `origin` names the port, as WebKit writes it.
fn folder_of(storage: &Path, port: u16) -> Option<PathBuf> {
    let mut wanted = Vec::new();
    for word in ["http", "127.0.0.1"] {
        wanted.extend((word.len() as u32).to_le_bytes());
        wanted.push(1);
        wanted.extend(word.as_bytes());
    }
    wanted.push(1);
    wanted.extend(port.to_le_bytes());
    let inside = |folder: &Path| -> io::Result<Vec<PathBuf>> {
        fs::read_dir(folder)?.map(|entry| entry.map(|entry| entry.path())).collect()
    };
    let folders = inside(storage).ok()?.into_iter().flat_map(|folder| inside(&folder).unwrap_or_default());
    folders.into_iter().find(|folder| {
        files::read_shared(&folder.join("origin"))
            .is_ok_and(|origin| origin.windows(wanted.len()).any(|part| part == wanted))
    })
}

/// There is a profile without an account too: `auth` tells them apart.
fn is_signed_in(file: &Path) -> bool {
    let read = open(file).and_then(|storage| {
        storage.query_row("SELECT value FROM ItemTable WHERE key = 'profile'", [], |row| {
            Ok(match row.get_ref(0)? {
                ValueRef::Text(text) => String::from_utf8_lossy(text).into_owned(),
                ValueRef::Blob(bytes) => {
                    let units: Vec<u16> =
                        bytes.as_chunks().0.iter().map(|two| u16::from_le_bytes(*two)).collect();
                    String::from_utf16_lossy(&units)
                }
                _ => String::new(),
            })
        })
    });
    let profile: Value = read.ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
    profile.get("auth").is_some_and(|auth| !auth.is_null())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn storage(home: &Path, name: &str, port: u16, profile: &str) -> PathBuf {
        let folder = home.join(STORAGE).join(name).join(name);
        let file = folder.join(FILE);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let mut origin = b"\x04\0\0\0\x01http\x09\0\0\0\x01127.0.0.1\x01".to_vec();
        origin.extend(port.to_le_bytes());
        fs::write(folder.join("origin"), origin).unwrap();
        write(&file, profile);
        file
    }

    fn write(file: &Path, profile: &str) {
        let _ = fs::remove_file(file);
        let bytes: Vec<u8> = profile.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let storage = Connection::open(file).unwrap();
        storage.execute_batch("CREATE TABLE ItemTable (key TEXT, value BLOB)").unwrap();
        storage.execute("INSERT INTO ItemTable VALUES ('profile', ?)", [bytes]).unwrap();
    }

    #[test]
    fn the_account_comes_once_and_nothing_is_lost() {
        let home = tempfile::tempdir().unwrap();
        let (none, account) = (r#"{"auth":null}"#, r#"{"auth":{"key":"x"}}"#);
        assert!(!bring_account(home.path()).unwrap());
        storage(home.path(), "a", FORMER, account);
        assert!(!bring_account(home.path()).unwrap(), "Stremio never ran on the relay");
        let ours = storage(home.path(), "b", OURS, none);
        // Cut in the middle, the time before.
        fs::write(ours.with_extension("sqlite3.bak-new"), "half").unwrap();
        assert!(bring_account(home.path()).unwrap());
        assert!(is_signed_in(&ours) && ours.with_extension("sqlite3.bak").is_file());
        write(&ours, none);
        assert!(!bring_account(home.path()).unwrap(), "signed out on purpose");
    }

    #[test]
    fn an_account_that_is_there_stays() {
        let home = tempfile::tempdir().unwrap();
        storage(home.path(), "a", FORMER, r#"{"auth":{"key":"old"}}"#);
        storage(home.path(), "b", OURS, r#"{"auth":{"key":"new"}}"#);
        assert!(!bring_account(home.path()).unwrap());
    }
}
