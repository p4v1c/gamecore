//! Unpacks a release or an addon: `.tar.gz` on Linux, `.zip` on Windows.
//!
//! Nothing outside the folder, no link, and never more than announced: an addon comes from the internet
//! without a signature.

use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{BufReader, Read},
    path::{Component, Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use flate2::read::GzDecoder;

use crate::update::swap::flush;

struct Entry {
    path: PathBuf,
    is_folder: bool,
    size: u64,
    /// The rights of Linux.
    mode: Option<u32>,
}

/// Bytes on the disk once unpacked.
pub fn unpacked_size(archive: &Path) -> Result<u64> {
    let mut total = 0_u64;
    each(archive, &mut |entry, _| {
        total = total.saturating_add(entry.size);
        Ok(())
    })?;
    Ok(total)
}

/// `without`: how many folders to take off the front of each name; GitHub puts one around a repository.
///
/// Everything is on the disk, and not only in memory, when this comes back.
pub fn unpack(archive: &Path, into: &Path, without: usize, max_bytes: u64) -> Result<()> {
    let mut room = max_bytes;
    let mut folders = BTreeSet::from([into.to_owned()]);
    fs::create_dir_all(into).with_context(|| into.display().to_string())?;
    each(archive, &mut |entry, content| {
        let inside: PathBuf = entry.path.components().skip(without).collect();
        if inside.as_os_str().is_empty() {
            return Ok(());
        }
        let target = into.join(&inside);
        let folder = if entry.is_folder { Some(target.as_path()) } else { target.parent() };
        if let Some(folder) = folder {
            fs::create_dir_all(folder).with_context(|| folder.display().to_string())?;
            folders
                .extend(folder.ancestors().take_while(|above| above.starts_with(into)).map(Path::to_owned));
        }
        if entry.is_folder {
            return Ok(());
        }
        // `create_new`: two entries of one name, or two that differ by their case on Windows.
        let mut file = File::create_new(&target).with_context(|| target.display().to_string())?;
        let written = std::io::copy(&mut content.take(room.saturating_add(1)), &mut file)
            .with_context(|| target.display().to_string())?;
        let Some(left) = room.checked_sub(written) else {
            bail!("the archive holds more than {} MB", max_bytes / 1_000_000)
        };
        room = left;
        set_mode(&file, entry.mode)?;
        file.sync_all().with_context(|| target.display().to_string())
    })?;
    for folder in folders {
        flush(&folder);
    }
    Ok(())
}

/// What one file of the archive holds.
pub fn read(archive: &Path, name: &str) -> Result<Vec<u8>> {
    let mut content = Vec::new();
    each(archive, &mut |entry, read| {
        if entry.path == Path::new(name) && !entry.is_folder {
            read.read_to_end(&mut content)?;
        }
        Ok(())
    })?;
    if content.is_empty() {
        bail!("the archive holds no {name}");
    }
    Ok(content)
}

/// One file of the archive, whole or not at all.
pub fn extract(archive: &Path, name: &str, to: &Path) -> Result<()> {
    let content = read(archive, name)?;
    let beside = to.with_extension("new");
    let file = File::create(&beside).with_context(|| beside.display().to_string())?;
    set_mode(&file, Some(0o755))?;
    drop(file);
    // Keeps the rights of the file it replaces.
    fs::write(&beside, &content).with_context(|| beside.display().to_string())?;
    File::options().write(true).open(&beside)?.sync_all()?;
    platform::files::replace_file(&beside, to).with_context(|| to.display().to_string())?;
    flush(to.parent().unwrap_or(Path::new("")));
    Ok(())
}

#[cfg(target_os = "linux")]
fn set_mode(file: &File, mode: Option<u32>) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    // Whether it is a program, and nothing else: no archive says who may write or whose rights it runs with.
    let is_program = mode.is_some_and(|mode| mode & 0o111 != 0);
    Ok(file.set_permissions(fs::Permissions::from_mode(if is_program { 0o755 } else { 0o644 }))?)
}

#[cfg(windows)]
fn set_mode(_file: &File, _mode: Option<u32>) -> Result<()> {
    Ok(())
}

type Visit<'a> = &'a mut dyn FnMut(Entry, &mut dyn Read) -> Result<()>;

fn each(archive: &Path, visit: Visit) -> Result<()> {
    let file = File::open(archive).with_context(|| archive.display().to_string())?;
    let read = if archive.extension().is_some_and(|extension| extension == "zip") {
        each_of_zip(file, visit)
    } else {
        each_of_tar(file, visit)
    };
    read.with_context(|| format!("{} cannot be unpacked", archive.display()))
}

fn each_of_zip(file: File, visit: Visit) -> Result<()> {
    let mut archive = zip::ZipArchive::new(BufReader::new(file))?;
    for number in 0..archive.len() {
        let mut found = archive.by_index(number)?;
        let name = found.name()?.into_owned();
        if found.is_symlink() {
            bail!("it holds a link: {name}");
        }
        let entry = Entry {
            path: checked(&name)?,
            is_folder: found.is_dir(),
            size: found.size(),
            mode: found.unix_mode(),
        };
        visit(entry, &mut found)?;
    }
    Ok(())
}

fn each_of_tar(file: File, visit: Visit) -> Result<()> {
    let mut archive = tar::Archive::new(GzDecoder::new(BufReader::new(file)));
    for found in archive.entries()? {
        let mut found = found?;
        let kind = found.header().entry_type();
        // What GitHub writes at the start: the name of the commit.
        if kind.is_pax_global_extensions() {
            continue;
        }
        let name = found.path()?.to_str().context("it holds a name that is not UTF-8")?.to_owned();
        if !kind.is_file() && !kind.is_dir() {
            bail!("it holds something that is not a file: {name}");
        }
        let entry = Entry {
            path: checked(&name)?,
            is_folder: kind.is_dir(),
            size: found.size(),
            mode: found.header().mode().ok(),
        };
        visit(entry, &mut found)?;
    }
    Ok(())
}

/// The name, when it stays in its folder on both systems: `a:b` is a second stream of `a` on Windows.
fn checked(name: &str) -> Result<PathBuf> {
    let path: PathBuf = Path::new(name).components().filter(|part| *part != Component::CurDir).collect();
    let is_inside = path.components().all(|part| matches!(part, Component::Normal(_)));
    if !is_inside || name.contains(['\\', ':', '\0']) {
        bail!("it holds a path outside its folder: {name}");
    }
    Ok(path)
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io::Write;

    use super::*;

    /// Makes an archive of the type its name says.
    pub fn pack(archive: &Path, files: &[(&str, &str)]) {
        let file = File::create(archive).unwrap();
        if archive.extension().is_some_and(|extension| extension == "zip") {
            let mut zip = zip::ZipWriter::new(file);
            for (name, content) in files {
                zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
                zip.write_all(content.as_bytes()).unwrap();
            }
            zip.finish().unwrap();
            return;
        }
        let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(file, flate2::Compression::fast()));
        for (name, content) in files {
            let mut header = tar::Header::new_gnu();
            // Written by hand: the library refuses the names these tests are about.
            header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
            header.set_size(content.len() as u64);
            header.set_mode(if name.starts_with("bin/") { 0o4777 } else { 0o600 });
            header.set_cksum();
            tar.append(&header, content.as_bytes()).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap();
    }

    const KINDS: [&str; 2] = ["a.zip", "a.tar.gz"];

    #[test]
    fn an_archive_gives_its_files_back() {
        for kind in KINDS {
            let folder = tempfile::tempdir().unwrap();
            let (archive, into) = (folder.path().join(kind), folder.path().join("out"));
            pack(&archive, &[("top/VERSION", "v1"), ("top/bin/tool", "x"), ("top/a/b/c", "deep")]);
            assert_eq!(unpacked_size(&archive).unwrap(), 7);
            unpack(&archive, &into, 1, 7).unwrap();
            assert_eq!(fs::read_to_string(into.join("a/b/c")).unwrap(), "deep");
            assert!(unpack(&archive, &folder.path().join("small"), 1, 6).is_err(), "{kind}");
        }
    }

    // spec 11 R89
    #[test]
    fn a_path_outside_the_folder_is_refused() {
        for kind in KINDS {
            for name in ["../evil", "a/../../evil", "/tmp/evil", "C:evil", "a\\..\\..\\evil", "a:stream"] {
                let folder = tempfile::tempdir().unwrap();
                let (archive, into) = (folder.path().join(kind), folder.path().join("in/out"));
                pack(&archive, &[(name, "x")]);
                assert!(unpack(&archive, &into, 0, 100).is_err(), "{kind} {name}");
                assert_eq!(fs::read_dir(&into).unwrap().count(), 0, "{kind} {name}");
            }
        }
    }

    #[test]
    fn a_link_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        let archive = folder.path().join("a.tar.gz");
        let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(
            File::create(&archive).unwrap(),
            flate2::Compression::fast(),
        ));
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Symlink);
        header.set_size(0);
        tar.append_link(&mut header, "out", "/etc").unwrap();
        tar.into_inner().unwrap().finish().unwrap();
        assert!(unpack(&archive, &folder.path().join("out"), 0, 100).is_err());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_file_gets_no_right_from_its_archive() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let archive = folder.path().join("a.tar.gz");
        pack(&archive, &[("bin/tool", "x"), ("text", "y")]);
        unpack(&archive, folder.path(), 0, 100).unwrap();
        let mode = |name: &str| fs::metadata(folder.path().join(name)).unwrap().permissions().mode() & 0o7777;
        assert_eq!((mode("bin/tool"), mode("text")), (0o755, 0o644));
    }
}
