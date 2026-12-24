//! Which game this is. Settings files are named after the answer.

pub mod formats;
mod iso9660;
pub mod names;
mod sfo;

use std::{
    collections::HashMap,
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex, PoisonError},
    time::SystemTime,
};

use regex::bytes::Regex;

use super::GameIds;
use crate::packs::{GameIdKind, LocalFormat};

/// The largest cartridge is some hundred megabytes. Beyond, a pack chose the wrong way to name its games, and
/// reading a disc would hold a launch behind a black screen.
const MAX_HASHED_BYTES: u64 = 512 * 1024 * 1024;
const MAX_WIIU_BYTES: u64 = 256 * 1024;

#[expect(clippy::unwrap_used, reason = "a constant pattern, compiled by the tests")]
static WIIU_TITLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?-u)<title_id[^>]*>\s*([0-9A-Fa-f]{16})\s*</title_id>").unwrap());

/// The checksums already made, forgotten when the file is replaced.
#[derive(Default)]
pub struct Checksums(Mutex<HashMap<(PathBuf, u64, SystemTime), String>>);

/// Reads what the pack says can be read. Never fails: a game nobody can name is still a game.
pub fn read(
    format: Option<LocalFormat>,
    kind: Option<GameIdKind>,
    rom: &Path,
    checksums: &Checksums,
) -> GameIds {
    let written = format.map(|format| formats::description(format, rom)).unwrap_or_default();
    let written = written.get("TITLE").map(String::as_str).unwrap_or_default();
    GameIds {
        game_id: kind.and_then(|kind| identity(kind, rom, checksums)),
        serial: format.and_then(|format| formats::serial(format, rom)),
        title: some_text(&one_line(written)),
        search_title: some_text(&for_search(written)),
    }
}

/// A game brings its own files. Opening a pipe among them would wait for ever.
pub fn open_file(path: &Path) -> io::Result<File> {
    if !path.metadata()?.is_file() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a file"));
    }
    File::open(path)
}

fn some_text(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_owned())
}

pub fn one_line(title: &str) -> String {
    title.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The databases know neither the signs nor what follows the first line: "Game of the Year" gave nothing.
fn for_search(title: &str) -> String {
    one_line(&title.split('\n').next().unwrap_or_default().replace(['™', '®', '©'], ""))
}

fn identity(kind: GameIdKind, rom: &Path, checksums: &Checksums) -> Option<String> {
    match kind {
        GameIdKind::Ps3 => written_id(LocalFormat::Ps3, "TITLE_ID", rom),
        GameIdKind::Ps4 => written_id(LocalFormat::Ps4, "TITLE_ID", rom),
        GameIdKind::Psp => written_id(LocalFormat::Psp, "DISC_ID", rom),
        GameIdKind::Gcwii => formats::serial(LocalFormat::Gcwii, rom),
        GameIdKind::Playstation => formats::serial(LocalFormat::Playstation, rom),
        GameIdKind::Wiiu => formats::wiiu_descriptions(rom).iter().find_map(|path| wiiu_title(path)),
        GameIdKind::Hash => checksums.of(rom).unwrap_or_else(|error| {
            log::warn!("{}: no checksum: {error}", rom.display());
            None
        }),
        GameIdKind::Filename => names::identity(&rom.file_name()?.to_string_lossy()),
    }
}

/// It becomes a file name: letters and digits only.
fn written_id(format: LocalFormat, key: &str, rom: &Path) -> Option<String> {
    let id = formats::description(format, rom).get(key)?.trim().to_owned();
    let is_id = (9..=16).contains(&id.len()) && id.bytes().all(|byte| byte.is_ascii_alphanumeric());
    is_id.then_some(id)
}

/// In lower case, as Cemu names its files: in the other case it walks past them without a word.
fn wiiu_title(path: &Path) -> Option<String> {
    let mut content = Vec::new();
    open_file(path).ok()?.take(MAX_WIIU_BYTES + 1).read_to_end(&mut content).ok()?;
    if content.len() as u64 > MAX_WIIU_BYTES {
        return None;
    }
    let found = WIIU_TITLE.captures(&content)?;
    Some(String::from_utf8_lossy(found.get(1)?.as_bytes()).to_lowercase())
}

impl Checksums {
    /// The CRC-32 of the whole file: two games of a series share long stretches. `None`: too large, or a folder.
    fn of(&self, rom: &Path) -> io::Result<Option<String>> {
        let found = rom.metadata()?;
        if !found.is_file() || found.len() > MAX_HASHED_BYTES {
            return Ok(None);
        }
        let mut file = File::open(rom)?;
        let key = (rom.to_owned(), found.len(), found.modified()?);
        if let Some(known) = self.0.lock().unwrap_or_else(PoisonError::into_inner).get(&key) {
            return Ok(Some(known.clone()));
        }
        let mut hasher = crc32fast::Hasher::new();
        let mut part = vec![0; 1024 * 1024];
        loop {
            match file.read(&mut part)? {
                0 => break,
                length => hasher.update(part.get(..length).unwrap_or_default()),
            }
        }
        let checksum = format!("{:08X}", hasher.finalize());
        self.0.lock().unwrap_or_else(PoisonError::into_inner).insert(key, checksum.clone());
        Ok(Some(checksum))
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, time::Duration};

    use super::*;

    const KINDS: [GameIdKind; 8] = [
        GameIdKind::Ps3,
        GameIdKind::Ps4,
        GameIdKind::Psp,
        GameIdKind::Gcwii,
        GameIdKind::Playstation,
        GameIdKind::Wiiu,
        GameIdKind::Hash,
        GameIdKind::Filename,
    ];

    fn identity_of(kind: GameIdKind, rom: &Path) -> Option<String> {
        identity(kind, rom, &Checksums::default())
    }

    // spec 02 R33; spec 04 R30
    #[test]
    fn a_wii_u_title_is_in_lower_case_and_found_beside_the_program() {
        let folder = tempfile::tempdir().unwrap();
        let game = folder.path().join("Meadow");
        fs::create_dir_all(game.join("meta")).unwrap();
        fs::create_dir_all(game.join("code")).unwrap();
        let meta = r#"<menu><title_id type="hexBinary" length="8">00050000101DEADE</title_id></menu>"#;
        fs::write(game.join("meta/meta.xml"), meta).unwrap();
        let (program, image) = (game.join("code/meadow.rpx"), folder.path().join("Meadow.wux"));
        fs::write(&program, "").unwrap();
        fs::write(&image, "WUX0").unwrap();
        for rom in [&game, &program] {
            assert_eq!(identity_of(GameIdKind::Wiiu, rom).unwrap(), "00050000101deade");
        }
        assert_eq!(identity_of(GameIdKind::Wiiu, &image), None);
    }

    // spec 02 R34; spec 04 R30
    #[test]
    fn a_checksum_covers_the_whole_file_and_follows_it() {
        let folder = tempfile::tempdir().unwrap();
        let rom = folder.path().join("a.sfc");
        let checksums = Checksums::default();
        fs::write(&rom, "123456789").unwrap();
        assert_eq!(checksums.of(&rom).unwrap().unwrap(), "CBF43926");
        fs::write(&rom, "123456780").unwrap();
        let later = SystemTime::now() + Duration::from_secs(2);
        File::options().write(true).open(&rom).unwrap().set_modified(later).unwrap();
        assert_ne!(checksums.of(&rom).unwrap().unwrap(), "CBF43926");

        File::options().write(true).open(&rom).unwrap().set_len(MAX_HASHED_BYTES + 1).unwrap();
        assert_eq!(checksums.of(&rom).unwrap(), None);
    }

    // spec 02 R32, R36; spec 04 R30
    #[test]
    fn every_kind_has_a_reader_and_none_falls_on_another_file() {
        let folder = tempfile::tempdir().unwrap();
        let rom = folder.path().join("(USA).iso");
        for content in [&b""[..], b"not a game", &[0xFF; 70_000]] {
            fs::write(&rom, content).unwrap();
            for kind in KINDS.into_iter().filter(|kind| *kind != GameIdKind::Hash) {
                assert_eq!(identity_of(kind, &rom), None, "{kind:?}");
            }
            assert!(identity_of(GameIdKind::Hash, &rom).is_some());
        }
        for kind in KINDS.into_iter().filter(|kind| *kind != GameIdKind::Filename) {
            assert_eq!(identity_of(kind, &folder.path().join("missing")), None, "{kind:?}");
            assert_eq!(identity_of(kind, folder.path()), None, "{kind:?}");
        }
    }

    #[test]
    fn a_title_is_whole_for_the_list_and_short_for_a_search() {
        let folder = tempfile::tempdir().unwrap();
        let table =
            sfo::build(&[("TITLE", "Meadow™ 3:\u{a0}Tales\nGame of the Year"), ("TITLE_ID", "DEMO00001")]);
        fs::write(folder.path().join("PARAM.SFO"), table).unwrap();
        let ids = read(Some(LocalFormat::Ps3), Some(GameIdKind::Ps3), folder.path(), &Checksums::default());
        assert_eq!(ids.title.unwrap(), "Meadow™ 3: Tales Game of the Year");
        assert_eq!(ids.search_title.unwrap(), "Meadow 3: Tales");
        assert_eq!((ids.game_id.unwrap(), ids.serial.unwrap()), ("DEMO00001".into(), "DEMO00001".into()));
    }

    /// Opening a pipe waits for somebody to write in it: three of them held every request of the grid.
    #[cfg(unix)]
    #[test]
    fn a_pipe_is_never_opened() {
        let folder = tempfile::tempdir().unwrap();
        let pipe = |name: &str| {
            let path = folder.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            assert!(std::process::Command::new("mkfifo").arg(&path).status().unwrap().success());
            path
        };
        for name in ["PARAM.SFO", "ICON0.PNG", "meta/meta.xml", "sce_sys/param.sfo", "sce_sys/icon0.png"] {
            pipe(name);
        }
        let roms = [folder.path().to_owned(), pipe("a.iso"), pipe("a.bin")];
        let (done, wait) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for rom in roms {
                for kind in KINDS.into_iter().filter(|kind| *kind != GameIdKind::Filename) {
                    assert_eq!(identity_of(kind, &rom), None);
                }
                for format in [LocalFormat::Ps3, LocalFormat::Ps4, LocalFormat::Psp] {
                    assert!(formats::icon(format, &rom).is_none());
                }
            }
            done.send(()).unwrap();
        });
        wait.recv_timeout(Duration::from_secs(10)).expect("a pipe was opened");
    }
}
