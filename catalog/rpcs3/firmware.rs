//! The firmware the player dropped, installed by RPCS3 itself without a window. It asks nothing then, and ends
//! well whatever happened: its files say whether it worked.

use std::{
    fs::{self, File},
    io::{self, ErrorKind, Read, Seek, SeekFrom},
    path::Path,
    sync::LazyLock,
};

use platform::Answer;
use regex::Regex;

use crate::{bios::Outcome, foundation::errors::Result};

/// Of the update: its version, as a text.
const VERSION_ENTRY: u64 = 0x100;
const MAX_VERSION: u64 = 64;
/// It holds about ten files.
const MAX_ENTRIES: u64 = 100;
/// The last file that says that all are there.
const PROOF: &str = "dev_flash/sys/external/liblv2.sprx";
const VERSION: &str = "dev_flash/vsh/etc/version.txt";

#[expect(clippy::unwrap_used, reason = "a constant that a test runs")]
static RELEASE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"release:0*(\d+\.\d\d)").unwrap());

/// Puts the update in `rpcs3`, its folder, by `run`: RPCS3 with these arguments, to its end. Its outer error
/// says that RPCS3 was not started.
pub fn install(
    update: &Path,
    rpcs3: &Path,
    is_replacing: bool,
    run: &dyn Fn() -> Result<Result<Answer>>,
) -> Result<(Outcome, String)> {
    let failed = |why: &str| Ok((Outcome::Failed, why.to_owned()));
    let version = match version_of(update) {
        Ok(Some(version)) => version,
        Ok(None) => return failed("The PlayStation 3 update does not say its version."),
        // Shorter than it says.
        Err(error) if matches!(error.kind(), ErrorKind::InvalidData | ErrorKind::UnexpectedEof) => {
            return failed("The PlayStation 3 update is not whole. Copy it again.");
        }
        Err(error) => return Err(error.into()),
    };
    let there = installed(rpcs3);
    match &there {
        Some(there) if !is_replacing && *there == version => return Ok((Outcome::Same, String::new())),
        Some(there) if !is_replacing => {
            let why = format!("Firmware {there} is installed and was left alone. This one is {version}.");
            return Ok((Outcome::Kept, why));
        }
        _ => {}
    }
    let answer = match run() {
        Ok(answer) => answer,
        Err(error) => {
            log::warn!("rpcs3: its update cannot be made ready: {}", error.words());
            return failed("The PlayStation 3 update could not be copied. GameCore will try again.");
        }
    };
    let is_done = answer.as_ref().is_ok_and(Answer::is_success);
    log::info!("rpcs3 --installfw: {:?}", answer.map(|answer| answer.code).map_err(|error| error.words()));
    if !is_done {
        // Cut in the middle: without its version it does not pass for whole.
        match fs::remove_file(rpcs3.join(VERSION)) {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error.into()),
            _ => return failed("RPCS3 could not install it. GameCore will try again."),
        }
    }
    if installed(rpcs3).as_ref() != Some(&version) {
        return failed("RPCS3 did not install it. GameCore will try again.");
    }
    Ok((if there.is_some() { Outcome::Replaced } else { Outcome::Filed }, String::new()))
}

/// `4.90`. `None`: no whole firmware is there.
fn installed(rpcs3: &Path) -> Option<String> {
    if !rpcs3.join(PROOF).is_file() {
        return None;
    }
    let text = fs::read(rpcs3.join(VERSION)).ok()?;
    let text = String::from_utf8_lossy(&text);
    Some(RELEASE.captures(&text).and_then(|found| found.get(1)).map_or("unknown", |it| it.as_str()).into())
}

/// Of a `PS3UPDAT.PUP`: `SCEUF`, two versions, the number of entries, the size of the head and that of the
/// rest; then for each entry its id, its place and its size. Numbers of eight bytes, the largest digits first.
fn version_of(update: &Path) -> io::Result<Option<String>> {
    let damaged = || io::Error::from(ErrorKind::InvalidData);
    let mut file = File::open(update)?;
    let size = file.metadata()?.len();
    let mut magic = [0; 8];
    file.read_exact(&mut magic)?;
    let [_, _, count, head, rest] = numbers(&mut file)?;
    if !magic.starts_with(b"SCEUF") || count > MAX_ENTRIES || head.saturating_add(rest) > size {
        return Err(damaged());
    }
    for _ in 0..count {
        let [id, place, size, _] = numbers(&mut file)?;
        if id == VERSION_ENTRY && size < MAX_VERSION {
            file.seek(SeekFrom::Start(place))?;
            let mut text = String::new();
            file.take(size).read_to_string(&mut text)?;
            let text = text.trim_matches(['\0', '\n', '\r', ' ']);
            let number: f64 = text.parse().map_err(|_| damaged())?;
            return Ok(Some(format!("{number:.2}")));
        }
    }
    Ok(None)
}

fn numbers<const COUNT: usize>(file: &mut File) -> io::Result<[u64; COUNT]> {
    let mut found = [0; COUNT];
    for number in &mut found {
        let mut bytes = [0; 8];
        file.read_exact(&mut bytes)?;
        *number = u64::from_be_bytes(bytes);
    }
    Ok(found)
}

#[cfg(test)]
pub mod tests {
    use platform::files;

    use super::*;
    use crate::foundation::Error;

    pub fn update(version: &str) -> Vec<u8> {
        let mut bytes = b"SCEUF\0\0\0".to_vec();
        let head = 48 + 2 * 32;
        for number in [1, 0x1_0000, 2, head, 7] {
            bytes.extend(u64::to_be_bytes(number));
        }
        for number in [0x200, head, 0, 0, VERSION_ENTRY, head, 5, 0] {
            bytes.extend(u64::to_be_bytes(number));
        }
        bytes.extend(format!("{version}\n__").bytes());
        bytes
    }

    fn put(path: &Path, bytes: &[u8]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        files::write_atomically(path, bytes).unwrap();
    }

    /// What RPCS3 leaves.
    fn install_files(rpcs3: &Path, version: &str) {
        put(&rpcs3.join(PROOF), b"");
        put(&rpcs3.join(VERSION), format!("release:0{version}00:\nbuild:1\n").as_bytes());
    }

    fn ends_with(code: i32) -> Result<Result<Answer>> {
        Ok(Ok(Answer { code: Some(code), stdout: String::new(), stderr: String::new() }))
    }

    #[test]
    fn rpcs3_is_run_for_another_version_only_and_its_files_say_if_it_worked() {
        let pc = tempfile::tempdir().unwrap();
        let (file, rpcs3) = (pc.path().join("PS3UPDAT.PUP"), pc.path().join("rpcs3"));
        put(&file, &update("4.90"));
        let never = || -> Result<Result<Answer>> { panic!("RPCS3 was started") };
        let outcome = |is_replacing, run: &dyn Fn() -> Result<Result<Answer>>| {
            install(&file, &rpcs3, is_replacing, run).unwrap()
        };

        assert_eq!(outcome(false, &|| ends_with(0)).0, Outcome::Failed, "it says that it worked");
        let works = || {
            install_files(&rpcs3, "4.90");
            ends_with(0)
        };
        assert_eq!(outcome(false, &works).0, Outcome::Filed);
        assert_eq!(outcome(false, &never).0, Outcome::Same);
        assert_eq!(outcome(true, &works).0, Outcome::Replaced);

        install_files(&rpcs3, "4.88");
        let (kept, why) = outcome(false, &never);
        assert_eq!((kept, why.contains("4.88") && why.contains("4.90")), (Outcome::Kept, true), "{why}");
        assert_eq!(outcome(true, &|| Err(Error::unavailable("disk full"))).0, Outcome::Failed);
        assert!(rpcs3.join(VERSION).exists(), "RPCS3 touched nothing");
        for cut in [&(|| ends_with(1)) as &dyn Fn() -> Result<Result<Answer>>, &|| {
            Ok(Err(Error::unavailable("too long")))
        }] {
            install_files(&rpcs3, "4.88");
            assert_eq!(outcome(true, cut).0, Outcome::Failed);
            assert!(!rpcs3.join(VERSION).exists(), "what was cut does not pass for whole");
        }
        assert_eq!(outcome(false, &works).0, Outcome::Filed, "it is done again");
    }

    #[test]
    fn an_update_that_is_not_whole_starts_nothing() {
        let pc = tempfile::tempdir().unwrap();
        let file = pc.path().join("PS3UPDAT.PUP");
        let whole = update("4.90");
        let mut nameless = whole.clone();
        nameless[48 + 32 + 6] = 9;
        for (bytes, why) in [
            (&whole[..whole.len() - 3], "not whole"),
            (&whole[..60], "not whole"),
            (b"SCEUF", "not whole"),
            (&update("four"), "not whole"),
            (&nameless, "does not say"),
        ] {
            put(&file, bytes);
            let (outcome, said) = install(&file, pc.path(), false, &|| panic!("RPCS3 was started")).unwrap();
            assert_eq!((outcome, said.contains(why)), (Outcome::Failed, true), "{said}");
        }
    }
}
