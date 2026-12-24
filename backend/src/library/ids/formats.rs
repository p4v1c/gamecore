//! What a game holds about itself: its icon, its title, its serial. One reader per container, for the covers,
//! the titles and the settings alike, so that a game never has two identities. Spec 02 §1.9, 03 §2.11.

use std::{
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::LazyLock,
};

use regex::bytes::Regex;

use super::{
    iso9660::{Image, MAX_FILE_BYTES},
    open_file,
    sfo::{self, Table},
};
use crate::{foundation::text, packs::LocalFormat};

/// Where the header of the disc is copied in an `.rvz` or a `.wia`.
const RVZ_DISC_HEADER: u64 = 0x58;

#[expect(clippy::unwrap_used, reason = "a constant pattern, compiled by the tests")]
static BOOT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?-u)BOOT2?\s*=\s*cdrom0?:\\?([A-Za-z]{4})[_-]?(\d{3})\.?(\d{2})").unwrap()
});

/// A PNG. The console folders keep it as a file, a PSP image inside.
pub fn icon(format: LocalFormat, rom: &Path) -> Option<Vec<u8>> {
    let places: &[&str] = match format {
        LocalFormat::Ps3 => &["PS3_GAME/ICON0.PNG", "ICON0.PNG"],
        LocalFormat::Ps4 => &["sce_sys/icon0.png"],
        LocalFormat::Psp => return read_in_image(rom, "PSP_GAME/ICON0.PNG"),
        LocalFormat::Gcwii | LocalFormat::Playstation => return None,
    };
    places.iter().find_map(|place| read_limited(&rom.join(place)))
}

fn read_limited(path: &Path) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    open_file(path).ok()?.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= MAX_FILE_BYTES).then_some(bytes)
}

/// The texts of its `PARAM.SFO`. Empty for a format without one.
pub fn description(format: LocalFormat, rom: &Path) -> Table {
    let places: &[&str] = match format {
        LocalFormat::Ps3 => &["PS3_GAME/PARAM.SFO", "PS3_GAME/PARAM.sfo", "PARAM.SFO"],
        LocalFormat::Ps4 => &["sce_sys/param.sfo"],
        LocalFormat::Psp => {
            return read_in_image(rom, "PSP_GAME/PARAM.SFO")
                .map(|bytes| sfo::parse(&bytes))
                .unwrap_or_default();
        }
        LocalFormat::Gcwii | LocalFormat::Playstation => return Table::new(),
    };
    places.iter().map(|place| sfo::read(&rom.join(place))).find(|table| !table.is_empty()).unwrap_or_default()
}

/// The serial an exact search on the internet takes.
pub fn serial(format: LocalFormat, rom: &Path) -> Option<String> {
    match format {
        LocalFormat::Ps3 => {
            let id = description(format, rom).get("TITLE_ID")?.trim().to_owned();
            is_upper_name(&id, 9).then_some(id)
        }
        LocalFormat::Gcwii => gamecube_id(rom),
        LocalFormat::Playstation => {
            let content = read_in_image(rom, "SYSTEM.CNF")?;
            let found = BOOT.captures(&content)?;
            let part = |number| found.get(number).map(|part| String::from_utf8_lossy(part.as_bytes()));
            Some(format!("{}-{}{}", part(1)?.to_uppercase(), part(2)?, part(3)?))
        }
        LocalFormat::Ps4 | LocalFormat::Psp => None,
    }
}

fn is_upper_name(text: &str, length: usize) -> bool {
    text.len() == length && text.bytes().all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
}

fn read_in_image(rom: &Path, inner: &str) -> Option<Vec<u8>> {
    let suffix = suffix_of(rom);
    // A `.cso` is compressed: the search by name finds that game.
    if inner.starts_with("PSP_GAME") && suffix != ".iso" {
        return None;
    }
    Image::open(rom).ok()??.read_file(inner).ok()?
}

fn gamecube_id(rom: &Path) -> Option<String> {
    let mut file = open_file(rom).ok()?;
    if [".rvz", ".wia"].contains(&suffix_of(rom).as_str()) {
        let mut magic = [0; 4];
        file.read_exact(&mut magic).ok()?;
        if ![b"RVZ\x01", b"WIA\x01"].contains(&&magic) {
            return None;
        }
        file.seek(SeekFrom::Start(RVZ_DISC_HEADER)).ok()?;
    }
    let mut id = [0; 6];
    file.read_exact(&mut id).ok()?;
    let id = String::from_utf8_lossy(&id).into_owned();
    is_upper_name(&id, 6).then_some(id)
}

fn suffix_of(rom: &Path) -> String {
    let name = rom.file_name().unwrap_or_default().to_string_lossy();
    text::suffix(&name).to_lowercase()
}

/// Where the `meta.xml` of an extracted Wii U game may be. A list shows the folder, or the program in `code/`.
pub fn wiiu_descriptions(rom: &Path) -> Vec<PathBuf> {
    if rom.is_dir() {
        return vec![rom.join("meta/meta.xml"), rom.join("meta.xml")];
    }
    rom.ancestors().skip(1).take(2).map(|folder| folder.join("meta/meta.xml")).collect()
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::library::ids::iso9660;

    fn write(path: &Path, bytes: &[u8]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    #[test]
    fn a_console_folder_gives_its_icon_title_and_serial() {
        let folder = tempfile::tempdir().unwrap();
        let (ps3, ps4) = (folder.path().join("a"), folder.path().join("b"));
        write(&ps3.join("PS3_GAME/PARAM.SFO"), &sfo::build(&[("TITLE", "Tales"), ("TITLE_ID", "DEMO00001")]));
        write(&ps3.join("ICON0.PNG"), b"icon");
        write(&ps4.join("sce_sys/param.sfo"), &sfo::build(&[("TITLE", "Four")]));
        assert_eq!(serial(LocalFormat::Ps3, &ps3).unwrap(), "DEMO00001");
        assert_eq!(icon(LocalFormat::Ps3, &ps3).unwrap(), b"icon");
        assert_eq!(description(LocalFormat::Ps4, &ps4)["TITLE"], "Four");
        assert_eq!(serial(LocalFormat::Ps4, &ps4), None);
    }

    // spec 02 R39
    #[test]
    fn a_huge_icon_is_not_read() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("ICON0.PNG");
        write(&path, b"icon");
        fs::File::options().write(true).open(&path).unwrap().set_len(MAX_FILE_BYTES + 1).unwrap();
        assert_eq!(icon(LocalFormat::Ps3, folder.path()), None);
    }

    #[test]
    fn a_psp_image_is_opened_and_a_compressed_one_is_not() {
        let folder = tempfile::tempdir().unwrap();
        let image = iso9660::build(
            &[
                ("PSP_GAME/PARAM.SFO", &sfo::build(&[("DISC_ID", "DEMO12345")])),
                ("PSP_GAME/ICON0.PNG", b"icon"),
            ],
            (2048, 0),
        );
        let (iso, cso) = (folder.path().join("a.ISO"), folder.path().join("a.cso"));
        write(&iso, &image);
        write(&cso, &image);
        assert_eq!(description(LocalFormat::Psp, &iso)["DISC_ID"], "DEMO12345");
        assert_eq!(icon(LocalFormat::Psp, &iso).unwrap(), b"icon");
        assert!(description(LocalFormat::Psp, &cso).is_empty());
    }

    #[test]
    fn the_id_of_a_disc_is_read_from_its_header() {
        let folder = tempfile::tempdir().unwrap();
        let (iso, rvz) = (folder.path().join("a.iso"), folder.path().join("a.rvz"));
        write(&iso, b"GDEM01\0\0");
        let mut content = b"RVZ\x01".to_vec();
        content.resize(RVZ_DISC_HEADER as usize, 0);
        content.extend(b"RDEM01");
        write(&rvz, &content);
        assert_eq!(serial(LocalFormat::Gcwii, &iso).unwrap(), "GDEM01");
        assert_eq!(serial(LocalFormat::Gcwii, &rvz).unwrap(), "RDEM01");
        write(&rvz, b"GDEM01 is no such file");
        assert_eq!(serial(LocalFormat::Gcwii, &rvz), None);
    }

    #[test]
    fn a_playstation_serial_is_read_as_the_databases_write_it() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.bin");
        for (boot, wanted) in [
            (r"BOOT2 = cdrom0:\SLUS_209.46;1", Some("SLUS-20946")),
            (r"BOOT = cdrom:\sles_005.94;1", Some("SLES-00594")),
            ("BOOT = something", None),
        ] {
            write(&path, &iso9660::build(&[("SYSTEM.CNF", boot.as_bytes())], (2352, 24)));
            assert_eq!(serial(LocalFormat::Playstation, &path).as_deref(), wanted, "{boot}");
        }
    }
}
