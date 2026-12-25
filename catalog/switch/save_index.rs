//! The index of Ryujinx's saves, `bis/system/save/8000000000000000/`. A save is found by it alone, never by the
//! name of a folder. Every form here was measured on Ryujinx 1.3.3.
//!
//! `0/imkvdb.arc`: `IMKV`, zero, the number of entries; then for each `IMEN`, two sizes, the key and the
//! value, of 0x40 bytes. Numbers are little-endian.

use std::{
    collections::BTreeSet,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use platform::files;

use crate::foundation::{Error, errors::Result};

pub const SAVES: &str = "bis/user/save";
pub const INDEX: &str = "bis/system/save/8000000000000000";
const INDEX_ID: u64 = 0x8000_0000_0000_0000;
/// Of a new index, as Ryujinx makes it.
const INDEX_SIZE: u64 = 0xC_0000;
const ENTRY: usize = 0x40;
const EXTRA_DATA: usize = 0x200;
/// Of a key, what says whose save it is: title, player, static id, kind.
const IDENTITY: usize = 0x21;
/// The place of a save: the player's space.
const SPACE_USER: u8 = 1;

pub type User = [u8; 16];
pub const NOBODY: User = [0; 16];

const SYSTEM: u8 = 0;
/// Of one player.
pub const ACCOUNT: u8 = 1;
/// Of the whole console.
pub const DEVICE: u8 = 3;

/// The key of a save.
pub fn key(title: u64, user: &User, kind: u8) -> Vec<u8> {
    key_of(title, user, 0, kind)
}

fn key_of(title: u64, user: &User, static_id: u64, kind: u8) -> Vec<u8> {
    let mut key = [&title.to_le_bytes()[..], user, &static_id.to_le_bytes(), &[kind]].concat();
    key.resize(ENTRY, 0);
    key
}

fn number(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
}

/// The order LibHac wants: title, kind, player, static id, rank, index. Ryujinx ends at once on another one.
fn order(key: &[u8]) -> [u64; 7] {
    let number = |at| number(key, at).unwrap_or_default();
    let byte = |at| u64::from(key.get(at).copied().unwrap_or_default());
    [number(0), byte(32), number(8), number(16), number(24), byte(33), byte(34) | byte(35) << 8]
}

type Entries = Vec<(Vec<u8>, Vec<u8>)>;

/// `None`: not such an archive.
fn unpack(archive: &[u8]) -> Option<Entries> {
    let size = |at: usize| Some(u32::from_le_bytes(archive.get(at..at + 4)?.try_into().ok()?) as usize);
    if !archive.starts_with(b"IMKV") {
        return None;
    }
    let (count, mut at, mut entries) = (size(8)?, 12, Vec::new());
    for _ in 0..count {
        let (key, value) = (size(at + 4)?, size(at + 8)?);
        let (start, middle) = (at + 12, (at + 12).checked_add(key)?);
        let end = middle.checked_add(value)?;
        if archive.get(at..at + 4)? != b"IMEN" || key < IDENTITY || value < 8 {
            return None;
        }
        entries.push((archive.get(start..middle)?.to_vec(), archive.get(middle..end)?.to_vec()));
        at = end;
    }
    Some(entries)
}

fn pack(entries: &Entries) -> Vec<u8> {
    let mut entries: Vec<_> = entries.iter().collect();
    entries.sort_by_key(|(key, _)| order(key));
    let size = |bytes: &[u8]| u32::try_from(bytes.len()).unwrap_or(u32::MAX).to_le_bytes();
    let mut archive = b"IMKV\0\0\0\0".to_vec();
    archive.extend(u32::try_from(entries.len()).unwrap_or(u32::MAX).to_le_bytes());
    for (key, value) in entries {
        archive.extend([b"IMEN", &size(key)[..], &size(value), key, value].concat());
    }
    archive
}

/// Writes the two files Ryujinx wants beside the content of a save: whose it is, and its size. A size of zero
/// is made larger by Ryujinx when the game asks for more.
pub fn write_extra_data(folder: &Path, key: &[u8], owner: u64, size: u64) -> Result<()> {
    let mut commit = [0; 8];
    getrandom::fill(&mut commit).map_err(|error| anyhow::anyhow!("no random bytes: {error}"))?;
    let mut data = key.to_vec();
    // The owner, a date, its flags, then the size of the content and of its journal.
    data.extend([owner, 0, 0, size, size].iter().flat_map(|number| number.to_le_bytes()));
    data.extend(commit);
    data.resize(EXTRA_DATA, 0);
    for name in ["ExtraData0", "ExtraData1"] {
        files::write_atomically(&folder.join(name), &data)?;
    }
    Ok(())
}

pub struct Index {
    pub folder: PathBuf,
    pub saves: PathBuf,
    entries: Entries,
    /// The last id Ryujinx gave.
    last: u64,
}

impl Index {
    /// # Errors
    /// There is one and it cannot be read: nothing can be added to it.
    pub fn read(ryujinx: &Path) -> Result<Self> {
        let (folder, saves) = (ryujinx.join(INDEX), ryujinx.join(SAVES));
        let read = |name: &str| match files::read_shared(&folder.join("0").join(name)) {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            read => read.map(Some),
        };
        let archive = read("imkvdb.arc")?;
        // Ryujinx was cut while it put the new one in place, and repairs that when it starts.
        if archive.is_none() && folder.join("1/imkvdb.arc").exists() {
            return Err(Error::conflict("the list of Ryujinx's saves is not complete"));
        }
        let unreadable = || Error::conflict("the list of Ryujinx's saves cannot be read");
        let entries =
            archive.map_or(Some(Entries::new()), |archive| unpack(&archive)).ok_or_else(unreadable)?;
        let last =
            read("lastPublishedId")?.map_or(Some(0), |last| number(&last, 0)).ok_or_else(unreadable)?;
        Ok(Self { folder, saves, entries, last })
    }

    pub fn has(&self, key: &[u8]) -> bool {
        self.entries.iter().any(|(known, _)| known.get(..IDENTITY) == key.get(..IDENTITY))
    }

    /// After every id Ryujinx gave, and every folder on the disk.
    pub fn next_id(&self) -> Result<u64> {
        let of_index = self.entries.iter().filter_map(|(_, value)| number(value, 0));
        let mut used: BTreeSet<u64> = of_index.filter(|id| *id < INDEX_ID).chain([self.last]).collect();
        match fs::read_dir(&self.saves) {
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            entries => {
                for entry in entries? {
                    let name = entry?.file_name().to_string_lossy().into_owned();
                    let id = name.split('.').next().and_then(|id| u64::from_str_radix(id, 16).ok());
                    used.extend(id.filter(|id| *id < INDEX_ID));
                }
            }
        }
        Ok(used.last().copied().unwrap_or_default() + 1)
    }

    /// Adds a save, on the disk too.
    pub fn add(&mut self, key: Vec<u8>, id: u64) -> Result<()> {
        // Its id, a size and a state of zero, its space.
        let mut value = [&id.to_le_bytes()[..], &[0; 16], &[SPACE_USER]].concat();
        value.resize(ENTRY, 0);
        let mut entries = self.entries.clone();
        entries.push((key, value));
        let last = self.last.max(id);
        // `0` is what Ryujinx opens; `1` follows it.
        for name in ["0", "1"] {
            let folder = self.folder.join(name);
            if name == "0" {
                fs::create_dir_all(&folder)?;
            } else if !folder.is_dir() {
                continue;
            }
            files::write_atomically(&folder.join("imkvdb.arc"), &pack(&entries))?;
            files::write_atomically(&folder.join("lastPublishedId"), &last.to_le_bytes())?;
        }
        if !self.folder.join("ExtraData0").exists() {
            // A Ryujinx that never started.
            write_extra_data(&self.folder, &key_of(0, &NOBODY, INDEX_ID, SYSTEM), 0, INDEX_SIZE)?;
        }
        (self.entries, self.last) = (entries, last);
        Ok(())
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// The folder of each save, by its title and its kind, as Ryujinx finds it.
    pub fn by_title(ryujinx: &Path) -> Vec<((u64, u8), PathBuf)> {
        let index = Index::read(ryujinx).unwrap();
        let of = |(key, value): &(Vec<u8>, Vec<u8>)| {
            let id = number(value, 0).unwrap();
            ((number(key, 0).unwrap(), key[32]), ryujinx.join(SAVES).join(format!("{id:016x}")))
        };
        index.entries.iter().map(of).collect()
    }

    /// Takes the saves of a title out of the index, as Ryujinx does when the player deletes one.
    pub fn forget(ryujinx: &Path, title: u64) {
        let mut entries = Index::read(ryujinx).unwrap().entries;
        entries.retain(|(key, _)| number(key, 0) != Some(title));
        files::write_atomically(&ryujinx.join(INDEX).join("0/imkvdb.arc"), &pack(&entries)).unwrap();
    }

    fn written_by_ryujinx() -> Vec<u8> {
        let tests = crate::packs::testing::catalog().join("switch/tests");
        fs::read(tests.join("ryujinx-index/imkvdb.arc")).unwrap()
    }

    #[test]
    fn an_index_of_ryujinx_is_read_and_written_to_the_byte() {
        let archive = written_by_ryujinx();
        let entries = unpack(&archive).unwrap();
        assert_eq!((entries.len(), pack(&entries) == archive), (2, true));
        for damaged in [&archive[..archive.len() - 1], b"garbage", b"IMKV", b""] {
            assert!(unpack(damaged).is_none());
        }
    }

    #[test]
    fn an_index_that_cannot_be_read_is_not_an_empty_one() {
        let pc = tempfile::tempdir().unwrap();
        for (file, bytes) in
            [("1/imkvdb.arc", &written_by_ryujinx()[..]), ("0/lastPublishedId", b"1"), ("0/imkvdb.arc", b"x")]
        {
            let folder = pc.path().join(file.replace('/', "-"));
            let path = folder.join(INDEX).join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            files::write_atomically(&path, bytes).unwrap();
            assert!(Index::read(&folder).is_err(), "{file}");
        }
        assert_eq!(Index::read(pc.path()).unwrap().next_id().unwrap(), 1, "there is none");
    }

    /// Mario Kart 8 has one save for the player and one for the console: the kind decides.
    #[test]
    fn the_index_keeps_the_order_of_libhac() {
        let pc = tempfile::tempdir().unwrap();
        let user = [1; 16];
        let mut index = Index::read(pc.path()).unwrap();
        for (id, key) in
            [key(9, &NOBODY, DEVICE), key(9, &user, ACCOUNT), key(2, &user, DEVICE)].into_iter().enumerate()
        {
            index.add(key, id as u64 + 1).unwrap();
        }
        let titles: Vec<_> = by_title(pc.path()).into_iter().map(|(title, _)| title).collect();
        assert_eq!(titles, [(2, DEVICE), (9, ACCOUNT), (9, DEVICE)]);
        let extra = fs::read(pc.path().join(INDEX).join("ExtraData0")).unwrap();
        assert_eq!((extra.len(), number(&extra, 0x18)), (EXTRA_DATA, Some(INDEX_ID)));
        assert_eq!((number(&extra, 0x58), number(&extra, 0x60)), (Some(INDEX_SIZE), Some(INDEX_SIZE)));
    }

    #[test]
    fn an_id_is_never_given_twice() {
        let pc = tempfile::tempdir().unwrap();
        fs::create_dir_all(pc.path().join(SAVES).join("0000000000000007")).unwrap();
        let mut index = Index::read(pc.path()).unwrap();
        index.last = 3;
        assert_eq!(index.next_id().unwrap(), 8);
        index.last = 11;
        assert_eq!(index.next_id().unwrap(), 12);
    }
}
