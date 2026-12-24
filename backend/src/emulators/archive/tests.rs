//! `emulator.7z`, `link.7z` and `outside.7z` were made with 7-Zip 26.02: LZMA2, and BCJ2 for the program.

use std::{collections::BTreeMap, io::Write};

use sha2::{Digest, Sha256};
use tempfile::TempDir;
use zip::{ZipWriter, write::SimpleFileOptions};

use super::*;

/// The bytes of a zip.
pub fn zip_of<T: AsRef<[u8]>>(files: &[(&str, T)]) -> Vec<u8> {
    let mut zip = ZipWriter::new(io::Cursor::new(Vec::new()));
    for (name, content) in files {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(content.as_ref()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// The same, by a Unix program: each file with its rights.
pub fn programs_zip(files: &[(&str, u32)]) -> Vec<u8> {
    let mut zip = ZipWriter::new(io::Cursor::new(Vec::new()));
    for (name, mode) in files {
        zip.start_file(*name, SimpleFileOptions::default().unix_permissions(*mode)).unwrap();
        zip.write_all(b"#!").unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn unpack(archive: &Path, into: &Path, exclude: &[&str]) -> Result<PathBuf> {
    super::unpack(archive, into, exclude).map(|unpacked| unpacked.folder)
}

fn zipped(folder: &TempDir, files: &[(&str, &str)]) -> PathBuf {
    let path = folder.path().join("archive.zip");
    fs::write(&path, zip_of(files)).unwrap();
    path
}

/// Every file under `src` is a text: the contract test reads them all.
fn from_hex(text: &str) -> Vec<u8> {
    let digits: Vec<u32> = text.chars().filter_map(|digit| digit.to_digit(16)).collect();
    digits.chunks(2).map(|pair| (pair[0] * 16 + pair[1]) as u8).collect()
}

fn sevenz(folder: &TempDir, bytes: &[u8]) -> PathBuf {
    let path = folder.path().join("archive.7z");
    fs::write(&path, bytes).unwrap();
    path
}

fn tree(folder: &Path) -> BTreeMap<String, Vec<u8>> {
    let name = |file: &Path| file.strip_prefix(folder).unwrap().to_str().unwrap().replace('\\', "/");
    files_of(folder).iter().map(|file| (name(file), fs::read(file).unwrap())).collect()
}

fn refusal(archive: &Path, into: &Path) -> String {
    unpack(archive, into, &[]).unwrap_err().words()
}

#[test]
fn the_single_folder_of_an_archive_is_dropped() {
    let folder = tempfile::tempdir().unwrap();
    let into = folder.path().join("staged");
    let archive =
        zipped(&folder, &[("Emu-1/a.exe", "1"), ("Emu-1/lib/x.dll", "2"), ("Emu-1/shaders/y", "3")]);
    let program = unpack(&archive, &into, &["shaders"]).unwrap();
    assert_eq!(program, into.join("Emu-1"));
    assert_eq!(tree(&program).into_keys().collect::<Vec<_>>(), ["a.exe", "lib/x.dll"]);
    // And what was there before is gone.
    let archive = zipped(&folder, &[("a.exe", "1"), ("b", "2")]);
    assert_eq!(unpack(&archive, &into, &[]).unwrap(), into);
    assert_eq!(tree(&into).into_keys().collect::<Vec<_>>(), ["a.exe", "b"]);
}

/// As Azahar's is made.
#[test]
fn backslashes_are_folders() {
    let folder = tempfile::tempdir().unwrap();
    let files = [("azahar\\", ""), ("azahar\\azahar.exe", "1"), ("azahar\\plugins\\p.dll", "1")];
    let program = unpack(&zipped(&folder, &files), &folder.path().join("staged"), &[]).unwrap();
    assert_eq!(tree(&program).into_keys().collect::<Vec<_>>(), ["azahar.exe", "plugins/p.dll"]);
}

// spec 07 R36
#[test]
fn a_path_that_leads_elsewhere_on_either_system_is_refused() {
    let folder = tempfile::tempdir().unwrap();
    let into = folder.path().join("in/staged");
    for name in [
        "../x",
        "/x",
        "C:/x",
        "a\\..\\..\\x",
        "a/.. /x",
        "NUL",
        "a/x.",
        "a:b",
        "a//b",
        "com1.txt",
        "LPT¹",
        "a\nb",
    ] {
        let refused = refusal(&zipped(&folder, &[("ok.txt", "x"), (name, "x")]), &into);
        assert!(refused.contains("unsafe path"), "{name}: {refused}");
        assert!(files_of(&into).is_empty(), "{name}: nothing is written before all is checked");
    }
    let refused = refusal(&sevenz(&folder, &from_hex(include_str!("outside.7z.hex"))), &into);
    assert!(refused.contains("unsafe path"), "{refused}");
    assert!(!folder.path().join("in/a.txt").exists());
    for name in ["COM0", "console.txt", "a b/c.d", "nul_"] {
        assert_eq!(safe_path(name).unwrap(), name);
    }
}

// spec 07 R36
#[test]
fn a_link_is_refused() {
    let folder = tempfile::tempdir().unwrap();
    let into = folder.path().join("staged");
    assert!(
        refusal(&sevenz(&folder, &from_hex(include_str!("link.7z.hex"))), &into).contains("holds a link")
    );

    let path = folder.path().join("link.zip");
    let mut zip = ZipWriter::new(File::create(&path).unwrap());
    zip.add_symlink("lib", "/etc", SimpleFileOptions::default()).unwrap();
    zip.finish().unwrap();
    assert!(refusal(&path, &into).contains("holds a link"));
    assert!(files_of(&into).is_empty());
}

#[test]
fn a_7z_with_a_program_is_read() {
    let folder = tempfile::tempdir().unwrap();
    let archive = sevenz(&folder, &from_hex(include_str!("emulator.7z.hex")));
    let program = unpack(&archive, &folder.path().join("staged"), &["shaders"]).unwrap();
    let files = tree(&program);
    assert_eq!(files.keys().collect::<Vec<_>>(), ["emu.exe", "lib/none.txt", "lib/readme.txt"]);
    let hash: String = Sha256::digest(&files["emu.exe"]).iter().map(|byte| format!("{byte:02x}")).collect();
    assert_eq!(hash, "250298498000e32a5f703e6c7751c452e5701160126956eee4ac9111d6259e82");
}

#[test]
fn a_damaged_archive_is_one_sentence() {
    let folder = tempfile::tempdir().unwrap();
    let into = folder.path().join("staged");
    let archive = zipped(&folder, &[("a.exe", &"x".repeat(1000))]);
    let mut bytes = fs::read(&archive).unwrap();
    bytes[40] ^= 0xFF;
    fs::write(&archive, &bytes).unwrap();
    assert!(refusal(&archive, &into).starts_with("the archive could not be unpacked: "));

    let mut bytes = from_hex(include_str!("emulator.7z.hex"));
    bytes[100] ^= 0xFF;
    assert!(refusal(&sevenz(&folder, &bytes), &into).starts_with("the archive could not be unpacked: "));
    assert!(refusal(&sevenz(&folder, b"<html>not found"), &into).contains("could not be unpacked"));
}

// spec 07 R35
#[test]
fn room_is_looked_for_before_anything_is_written() {
    let folder = tempfile::tempdir().unwrap();
    let entry = |size| Entry { path: "a".into(), is_folder: false, is_link: false, size };
    let refused = check(vec![entry(u64::MAX), entry(1)], folder.path(), &[]).unwrap_err().words();
    assert!(refused.starts_with("not enough room on the drive of the data folder: "), "{refused}");
    let many = (0..=MAX_ENTRIES).map(|_| entry(0)).collect();
    assert!(check(many, folder.path(), &[]).unwrap_err().words().contains("too many"));
}

/// The decision of docs/architecture, P7. By hand:
/// `GAMECORE_RETROARCH=<RetroArch.7z of 1.22.2> cargo test -p backend --features fake retroarch_s_own -- --ignored`
#[test]
#[ignore = "needs a download of 200 MB"]
fn retroarch_s_own_archive_is_read() {
    let archive = PathBuf::from(std::env::var_os("GAMECORE_RETROARCH").unwrap());
    let folder = tempfile::tempdir().unwrap();
    let start = std::time::Instant::now();
    let program = unpack(&archive, &folder.path().join("staged"), &[]).unwrap();
    println!("{} files in {:?}", files_of(&program).len(), start.elapsed());
    let mut sums = String::new();
    for file in files_of(&program) {
        let name = file.strip_prefix(&program).unwrap().display().to_string();
        let hash: String =
            Sha256::digest(fs::read(&file).unwrap()).iter().map(|b| format!("{b:02x}")).collect();
        sums.push_str(&format!("{hash}  ./{name}\n"));
    }
    if let Some(list) = std::env::var_os("GAMECORE_SUMS") {
        fs::write(list, sums).unwrap();
    }
    let start = std::time::Instant::now();
    let program =
        unpack(&archive, &folder.path().join("staged"), crate::emulators::builds::RETROARCH_UNUSED).unwrap();
    println!("{} files in {:?}", files_of(&program).len(), start.elapsed());
}
