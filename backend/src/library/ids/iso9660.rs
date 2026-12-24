//! Pulls one small file out of a disc image, plain (`.iso`) or raw (`.bin`). Every number of the disc is
//! doubted: a damaged image, or one made on purpose, may claim anything.

use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::Path,
};

/// Bytes of a sector, and where its 2048 useful ones begin.
const LAYOUTS: [(u64, u64); 3] = [(2048, 0), (2352, 16), (2352, 24)];
const SECTOR: usize = 2048;
const VOLUME_SECTOR: u32 = 16;
const ROOT_RECORD: usize = 156;
/// The descriptions and icons read here are far smaller. A file as large as its disc would be held whole.
pub const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
const IS_FOLDER: u8 = 0x02;

pub struct Image {
    file: File,
    bytes: u64,
    sector_bytes: u64,
    first_byte: u64,
}

struct Extent {
    sector: u32,
    bytes: u32,
    is_folder: bool,
}

impl Image {
    /// `None`: not an image this reader knows, a compressed one for example.
    pub fn open(path: &Path) -> io::Result<Option<Self>> {
        let mut file = super::open_file(path)?;
        let bytes = file.metadata()?.len();
        for (sector_bytes, first_byte) in LAYOUTS {
            file.seek(SeekFrom::Start(u64::from(VOLUME_SECTOR) * sector_bytes + first_byte))?;
            let mut head = Vec::new();
            file.by_ref().take(6).read_to_end(&mut head)?;
            if head.get(1..) == Some(b"CD001".as_slice()) {
                return Ok(Some(Self { file, bytes, sector_bytes, first_byte }));
            }
        }
        Ok(None)
    }

    /// `PSP_GAME/ICON0.PNG`, case ignored.
    pub fn read_file(&mut self, path: &str) -> io::Result<Option<Vec<u8>>> {
        let volume = self.read_extent(VOLUME_SECTOR, SECTOR as u64)?;
        let Some(mut found) = volume.get(ROOT_RECORD..).and_then(read_extent_of) else { return Ok(None) };
        found.is_folder = true;
        for part in path.split('/') {
            if !found.is_folder {
                return Ok(None);
            }
            let folder = self.read_extent(found.sector, found.bytes.into())?;
            match find_in(&folder, part) {
                Some(entry) => found = entry,
                None => return Ok(None),
            }
        }
        self.read_extent(found.sector, found.bytes.into()).map(Some)
    }

    fn read_extent(&mut self, first_sector: u32, claimed: u64) -> io::Result<Vec<u8>> {
        let wanted = claimed.min(self.bytes).min(MAX_FILE_BYTES) as usize;
        let mut content = Vec::new();
        let mut sector = u64::from(first_sector);
        while content.len() < wanted {
            self.file.seek(SeekFrom::Start(sector * self.sector_bytes + self.first_byte))?;
            if self.file.by_ref().take(SECTOR as u64).read_to_end(&mut content)? == 0 {
                break;
            }
            sector += 1;
        }
        content.truncate(wanted);
        Ok(content)
    }
}

fn find_in(folder: &[u8], wanted: &str) -> Option<Extent> {
    let mut at = 0;
    while let Some(&length) = folder.get(at) {
        if length == 0 {
            // The end of a sector is filled with zeros.
            at = (at / SECTOR + 1) * SECTOR;
            continue;
        }
        let record = folder.get(at..folder.len().min(at + usize::from(length)))?;
        at += usize::from(length);
        let Some(&name_length) = record.get(32).filter(|_| record.len() >= 34) else { continue };
        let name = record.get(33..record.len().min(33 + usize::from(name_length)))?;
        let name = name.split(|byte| *byte == b';').next()?;
        let name = String::from_utf8_lossy(name);
        if name.trim_end_matches('.').eq_ignore_ascii_case(wanted) {
            return read_extent_of(record);
        }
    }
    None
}

fn read_extent_of(record: &[u8]) -> Option<Extent> {
    let number = |at: usize| Some(u32::from_le_bytes(record.get(at..)?.first_chunk().copied()?));
    Some(Extent { sector: number(2)?, bytes: number(10)?, is_folder: record.get(25)? & IS_FOLDER != 0 })
}

/// Makes a small image with these files, one folder deep at most. For the tests of every reader.
#[cfg(test)]
pub fn build(files: &[(&str, &[u8])], (sector_bytes, first_byte): (u64, u64)) -> Vec<u8> {
    fn record(name: &[u8], sector: usize, bytes: usize, flags: u8) -> Vec<u8> {
        let mut record = vec![0; 33];
        record[2..6].copy_from_slice(&(sector as u32).to_le_bytes());
        record[10..14].copy_from_slice(&(bytes as u32).to_le_bytes());
        record[25] = flags;
        record[32] = name.len() as u8;
        record.extend(name);
        record.resize(record.len().next_multiple_of(2), 0);
        record[0] = record.len() as u8;
        record
    }
    let mut sectors = vec![vec![0u8; SECTOR]; 18];
    let mut root = [record(b"\0", 17, SECTOR, IS_FOLDER), record(b"\x01", 17, SECTOR, IS_FOLDER)].concat();
    let mut folders = std::collections::BTreeMap::<&str, Vec<u8>>::new();
    for (path, content) in files {
        let first = sectors.len();
        for part in content.chunks(SECTOR) {
            let mut sector = part.to_vec();
            sector.resize(SECTOR, 0);
            sectors.push(sector);
        }
        match path.split_once('/') {
            Some((folder, name)) => {
                let entry = record(format!("{name};1").as_bytes(), first, content.len(), 0);
                folders.entry(folder).or_default().extend(entry);
            }
            None => root.extend(record(format!("{path};1").as_bytes(), first, content.len(), 0)),
        }
    }
    for (name, mut content) in folders {
        root.extend(record(name.as_bytes(), sectors.len(), SECTOR, IS_FOLDER));
        content.resize(SECTOR, 0);
        sectors.push(content);
    }
    root.resize(SECTOR, 0);
    sectors[17] = root;
    sectors[16][..6].copy_from_slice(b"\x01CD001");
    let of_root = record(b"\0", 17, SECTOR, IS_FOLDER);
    sectors[16][ROOT_RECORD..ROOT_RECORD + of_root.len()].copy_from_slice(&of_root);

    let mut image = Vec::new();
    for sector in sectors {
        let end = image.len() + sector_bytes as usize;
        image.resize(image.len() + first_byte as usize, 0);
        image.extend(sector);
        image.resize(end, 0);
    }
    image
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn read(image: &[u8], path: &str) -> Option<Vec<u8>> {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("game.iso");
        fs::write(&file, image).unwrap();
        Image::open(&file).unwrap()?.read_file(path).unwrap()
    }

    #[test]
    fn a_file_is_found_in_every_layout() {
        let long = vec![7u8; 5000];
        for layout in LAYOUTS {
            let image = build(&[("SYSTEM.CNF", b"BOOT"), ("PSP_GAME/ICON0.PNG", &long)], layout);
            assert_eq!(read(&image, "system.cnf").unwrap(), b"BOOT", "{layout:?}");
            assert_eq!(read(&image, "PSP_GAME/ICON0.PNG").unwrap(), long, "{layout:?}");
            assert_eq!(read(&image, "PSP_GAME/OTHER"), None);
            assert_eq!(read(&image, "SYSTEM.CNF/OTHER"), None);
        }
        assert_eq!(read(b"CISO", "SYSTEM.CNF"), None);
    }

    /// Where the record of the only file of the root begins, in a plain image.
    const RECORD: usize = 17 * SECTOR + 2 * 34;

    // spec 02 R39
    #[test]
    fn a_file_that_claims_a_huge_size_is_read_up_to_a_limit() {
        let mut image = build(&[("SYSTEM.CNF", b"BOOT")], LAYOUTS[0]);
        image[RECORD + 10..RECORD + 14].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(read(&image, "SYSTEM.CNF").unwrap().len(), SECTOR, "the image ends there");

        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("large.iso");
        fs::write(&path, image).unwrap();
        File::options().write(true).open(&path).unwrap().set_len(1 << 30).unwrap();
        let content = Image::open(&path).unwrap().unwrap().read_file("SYSTEM.CNF").unwrap().unwrap();
        assert_eq!(content.len() as u64, MAX_FILE_BYTES);
    }

    // spec 02 R36
    #[test]
    fn a_damaged_image_never_panics() {
        let image = build(&[("SYSTEM.CNF", b"BOOT")], LAYOUTS[0]);
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("game.iso");
        for at in (16 * SECTOR + ROOT_RECORD..16 * SECTOR + ROOT_RECORD + 34).chain(RECORD..RECORD + 40) {
            let mut torn = image.clone();
            torn[at] = 0xFF;
            fs::write(&path, torn).unwrap();
            if let Ok(Some(mut image)) = Image::open(&path) {
                let _ = image.read_file("SYSTEM.CNF");
            }
        }
    }
}
