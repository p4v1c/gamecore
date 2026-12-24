//! `PARAM.SFO`: the table where a PS3, PS4 or PSP game names itself. Little endian.

use std::{collections::HashMap, io::Read, path::Path};

/// A real one holds some sixty short values. Entries may all name the same bytes: 1500 of them made 3 GB of
/// a file of 1 MB.
const MAX_KEYS: u32 = 256;
const MAX_VALUE_BYTES: u32 = 64 * 1024;
/// A real one is some kilobytes. One of 512 MB was once read whole.
const MAX_FILE_BYTES: u64 = 1024 * 1024;

const FIRST_ENTRY: usize = 20;
const ENTRY_BYTES: usize = 16;
const TEXT_FORMATS: [u16; 2] = [0x0204, 0x0004];

/// The texts of the table. Empty when anything is wrong with it.
pub type Table = HashMap<String, String>;

pub fn read(path: &Path) -> Table {
    let mut bytes = Vec::new();
    let read = super::open_file(path).and_then(|file| file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes));
    if read.is_err() {
        return Table::new();
    }
    if bytes.len() as u64 > MAX_FILE_BYTES {
        log::warn!("{}: too large for a PARAM.SFO, not read", path.display());
        return Table::new();
    }
    parse(&bytes)
}

pub fn parse(bytes: &[u8]) -> Table {
    read_table(bytes).unwrap_or_default()
}

fn read_table(bytes: &[u8]) -> Option<Table> {
    let (key_table, value_table, count) =
        (u32_at(bytes, 8)? as usize, u32_at(bytes, 12)? as usize, u32_at(bytes, 16)?);
    if !bytes.starts_with(b"\0PSF") || count > MAX_KEYS {
        return None;
    }
    let mut table = Table::new();
    for entry in 0..count as usize {
        let at = FIRST_ENTRY + entry * ENTRY_BYTES;
        let (key, format) = (u16_at(bytes, at)?, u16_at(bytes, at + 2)?);
        let (length, value) = (u32_at(bytes, at + 4)?, u32_at(bytes, at + 12)?);
        if length > MAX_VALUE_BYTES {
            return None;
        }
        let key = bytes.get(key_table.checked_add(key.into())?..)?;
        let key = std::str::from_utf8(key.split(|byte| *byte == 0).next()?).ok()?;
        if TEXT_FORMATS.contains(&format) {
            let value = value_table.checked_add(value as usize)?;
            // A dump cut short still gives the start of its last value.
            let end = value.checked_add(length as usize)?.min(bytes.len());
            let text = String::from_utf8_lossy(bytes.get(value..end).unwrap_or_default());
            table.insert(key.to_owned(), text.trim_end_matches('\0').to_owned());
        }
    }
    Some(table)
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..)?.first_chunk().copied()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..)?.first_chunk().copied()?))
}

/// Makes one, for the tests of every reader.
#[cfg(test)]
pub fn build(values: &[(&str, &str)]) -> Vec<u8> {
    let entries = FIRST_ENTRY + values.len() * ENTRY_BYTES;
    let (mut keys, mut texts, mut table) = (Vec::new(), Vec::new(), Vec::new());
    for (key, text) in values {
        table.extend((keys.len() as u16).to_le_bytes());
        table.extend(0x0204u16.to_le_bytes());
        table.extend((text.len() as u32 + 1).to_le_bytes());
        table.extend((text.len() as u32 + 1).to_le_bytes());
        table.extend((texts.len() as u32).to_le_bytes());
        keys.extend(key.bytes().chain([0]));
        texts.extend(text.bytes().chain([0]));
    }
    let mut bytes = b"\0PSF\x01\x01\0\0".to_vec();
    for number in [entries, entries + keys.len(), values.len()] {
        bytes.extend((number as u32).to_le_bytes());
    }
    [bytes, table, keys, texts].concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_texts_are_read() {
        let table = parse(&build(&[("TITLE", "Meadow Tales"), ("TITLE_ID", "DEMO00001")]));
        assert_eq!((table["TITLE"].as_str(), table["TITLE_ID"].as_str()), ("Meadow Tales", "DEMO00001"));
    }

    // spec 02 R37
    #[test]
    fn a_table_whose_entries_all_name_the_same_bytes_is_refused() {
        let mut bytes = b"\0PSF\x01\x01\0\0".to_vec();
        for number in [20u32 + 1500 * 16, 20 + 1500 * 16 + 2, 1500] {
            bytes.extend(number.to_le_bytes());
        }
        for _ in 0..1500 {
            bytes.extend([0, 0, 4, 2]);
            bytes.extend((1u32 << 20).to_le_bytes());
            bytes.extend([0; 8]);
        }
        bytes.extend(b"K\0");
        bytes.resize(bytes.len() + (1 << 20), b'x');
        assert!(parse(&bytes).is_empty());

        let mut one = build(&[("TITLE", "x")]);
        one[24..28].copy_from_slice(&(MAX_VALUE_BYTES + 1).to_le_bytes());
        assert!(parse(&one).is_empty(), "one value that is too long");
    }

    // spec 02 R38
    #[test]
    fn a_huge_file_is_not_read() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("PARAM.SFO");
        std::fs::write(&path, build(&[("TITLE", "x")])).unwrap();
        assert_eq!(read(&path).len(), 1);
        std::fs::File::options().write(true).open(&path).unwrap().set_len(512 << 20).unwrap();
        assert!(read(&path).is_empty());
    }

    // spec 02 R36
    #[test]
    fn a_torn_table_never_panics() {
        let whole = build(&[("TITLE", "Meadow Tales"), ("TITLE_ID", "DEMO00001")]);
        for end in 0..whole.len() {
            parse(&whole[..end]);
        }
        for at in 0..whole.len() {
            let mut torn = whole.clone();
            torn[at] = 0xFF;
            parse(&torn);
        }
    }
}
