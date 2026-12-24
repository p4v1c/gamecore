use std::{fs, thread};

use super::*;

fn folder() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

fn names_in(folder: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

// spec 01 R28
#[test]
fn a_write_replaces_the_whole_file_and_leaves_nothing_beside_it() {
    let folder = folder();
    let path = folder.path().join("theme.json");
    write_atomically(&path, b"a long first version").unwrap();
    write_atomically(&path, b"short").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"short");
    assert_eq!(names_in(folder.path()), ["theme.json"]);
}

// spec 01 R29
#[test]
fn a_name_as_long_as_the_disk_allows_can_be_written() {
    let folder = folder();
    let path = folder.path().join("x".repeat(255));
    write_atomically(&path, b"save").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"save");
}

// spec 01 R29
#[test]
fn two_writers_do_not_take_each_other_s_temporary() {
    let folder = folder();
    let path = folder.path().join("shared.json");
    thread::scope(|scope| {
        for writer in 0..4u8 {
            let path = &path;
            scope.spawn(move || {
                for _ in 0..20 {
                    write_atomically(path, &[writer; 4096]).unwrap();
                }
            });
        }
    });
    let bytes = fs::read(&path).unwrap();
    assert_eq!(bytes.len(), 4096);
    assert!(bytes.iter().all(|byte| *byte == bytes[0]));
    assert_eq!(names_in(folder.path()), ["shared.json"]);
}

#[test]
fn a_stream_that_breaks_leaves_the_old_file() {
    struct Breaks(bool);
    impl Read for Breaks {
        fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
            if std::mem::replace(&mut self.0, true) {
                return Err(io::Error::other("the archive is damaged"));
            }
            into[0] = b'x';
            Ok(1)
        }
    }
    let folder = folder();
    let path = folder.path().join("bios.bin");
    assert_eq!(copy_atomically(&mut &b"whole"[..], &path).unwrap(), 5);
    assert!(copy_atomically(&mut Breaks(false), &path).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"whole");
    assert_eq!(names_in(folder.path()), ["bios.bin"]);
}

#[test]
fn files_written_together_are_flushed_together() {
    let folder = folder();
    let files = ["a", "b"].map(|name| folder.path().join(name));
    for file in &files {
        write_unflushed(file, &mut &b"part"[..]).unwrap();
    }
    flush(&files).unwrap();
    assert!(flush(&[folder.path().join("missing")]).is_err());
}

#[test]
fn only_old_unfinished_files_are_swept_away() {
    let folder = folder();
    let old = std::time::SystemTime::now() - FORGOTTEN * 2;
    for (name, is_old) in [(".12-0.gamecore-tmp", true), (".13-0.gamecore-tmp", false), ("theme.json", true)]
    {
        let file = File::create(folder.path().join(name)).unwrap();
        if is_old {
            file.set_modified(old).unwrap();
        }
    }
    remove_leftovers(folder.path()).unwrap();
    assert_eq!(names_in(folder.path()), [".13-0.gamecore-tmp", "theme.json"]);
}

#[test]
fn a_missing_folder_is_an_error_not_a_new_folder() {
    let folder = folder();
    let path = folder.path().join("unplugged").join("theme.json");
    assert!(write_atomically(&path, b"{}").is_err());
    assert!(names_in(folder.path()).is_empty());
}

#[cfg(unix)]
#[test]
fn a_secret_is_for_this_account_only_and_other_rights_are_kept() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;

    let folder = folder();
    let secret = folder.path().join("auth_secret");
    write_private_atomically(&secret, b"32 bytes").unwrap();
    assert_eq!(mode(&secret), 0o600);
    write_atomically(&secret, b"again").unwrap();
    assert_eq!(mode(&secret), 0o600);
}

#[test]
fn a_folder_link_is_made_read_and_removed_without_touching_what_it_holds() {
    let folder = folder();
    let (target, link) = (folder.path().join("saves"), folder.path().join("link"));
    fs::create_dir(&target).unwrap();
    fs::write(target.join("game.srm"), b"save").unwrap();

    link_dir(&link, &target).unwrap();
    assert!(is_link(&link));
    assert!(!is_link(&target));
    assert_eq!(link_target(&link).unwrap(), std::path::absolute(&target).unwrap());
    assert_eq!(fs::read(link.join("game.srm")).unwrap(), b"save");
    assert!(link_dir(&link, &target).is_err(), "a taken name is refused");

    unlink_dir(&link).unwrap();
    assert!(!link.exists());
    assert_eq!(fs::read(target.join("game.srm")).unwrap(), b"save");

    // Windows gives it with a prefix that a junction does not understand.
    link_dir(&link, &target.canonicalize().unwrap()).unwrap();
    assert_eq!(fs::read(link.join("game.srm")).unwrap(), b"save");
}

#[test]
fn a_link_that_leads_nowhere_is_still_a_link() {
    let folder = folder();
    let (target, link) = (folder.path().join("gone"), folder.path().join("link"));
    fs::create_dir(&target).unwrap();
    link_dir(&link, &target).unwrap();
    fs::remove_dir(&target).unwrap();
    assert!(is_link(&link));
    unlink_dir(&link).unwrap();
    assert!(names_in(folder.path()).is_empty());
}

#[test]
fn a_real_folder_is_never_unlinked_and_a_link_needs_a_folder() {
    let folder = folder();
    let real = folder.path().join("real");
    fs::create_dir(&real).unwrap();
    assert!(unlink_dir(&real).is_err());
    assert!(real.is_dir());
    assert!(link_dir(&folder.path().join("link"), &folder.path().join("missing")).is_err());
}

#[test]
fn the_disk_of_a_folder_has_room_and_is_its_own() {
    let folder = folder();
    let space = disk_space(folder.path()).unwrap();
    assert!(space.free > 0 && space.free <= space.total);
    assert!(is_same_disk(folder.path(), folder.path()).unwrap());
}

// spec 01 R48
#[test]
fn a_file_is_removed_and_a_missing_one_is_no_error() {
    let folder = folder();
    let path = folder.path().join("old.log");
    fs::write(&path, b"line").unwrap();
    remove_or_empty(&path).unwrap();
    remove_or_empty(&path).unwrap();
    assert!(!path.exists());
}

// spec 01 R37
#[test]
fn an_absolute_name_is_another_place() {
    assert!(names_another_place("/etc/passwd"));
    assert!(!names_another_place("Zelda (Europe).nes"));
    assert!(!names_another_place("Disc 1/Game.cue"));
    // `:` is an ordinary letter of a file name on Linux.
    assert_eq!(names_another_place("D:x"), cfg!(windows));
    assert_eq!(names_another_place(r"\\host\share"), cfg!(windows));
}

/// P4 of the architecture: Windows must accept a rename over a file somebody reads.
#[test]
fn a_file_somebody_reads_can_be_replaced() {
    let folder = folder();
    let path = folder.path().join("systems.json");
    fs::write(&path, b"old").unwrap();
    let reader = File::open(&path).unwrap();
    write_atomically(&path, b"new").unwrap();
    drop(reader);
    assert_eq!(read_shared(&path).unwrap(), b"new");
}
