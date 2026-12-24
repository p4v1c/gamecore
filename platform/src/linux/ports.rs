//! Linux: ports. The permission of a script is its executable bit: a file sent over the network has none. Where
//! the disk keeps no permissions, it is the list of `gamecore port`, as on Windows.

use std::{
    fs::{self, File, Permissions},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

use crate::{
    Error, PortCommand, PortDesk, PortPermission, PortProgram, Ports, Result, linux_script, roots::Roots,
};

const EXECUTABLE: u32 = 0o111;
const READABLE: u32 = 0o444;
/// The disks a system or a home lies on, by the numbers of `statfs(2)`. One that is not here needs the list.
const KEEPS_THE_BIT: [i64; 10] = [
    0xEF53,      // ext2, ext3, ext4
    0x9123_683E, // btrfs
    0x5846_5342, // xfs
    0xF2F5_2010, // f2fs
    0x2FC1_2FC1, // zfs
    0xCA45_1A4E, // bcachefs
    0x3153_464A, // jfs
    0xF15F,      // ecryptfs
    0x794C_7630, // overlay
    0x0102_1994, // tmpfs
];

#[derive(Default)]
pub struct LinuxPorts;

impl Ports for LinuxPorts {
    fn suffix(&self) -> &'static str {
        ".sh"
    }

    fn needs_permission(&self, _file: &Path) -> bool {
        false
    }

    fn permission(&self, script: &Path) -> Result<PortPermission> {
        Ok(judged(
            is_executable(&fs::metadata(script)?),
            rustix::fs::statfs(script).map_err(std::io::Error::from)?.f_type,
        ))
    }

    /// On the open file: one put in its place meanwhile gets nothing.
    fn give_permission(&self, _script: &Path, held: &File, is_given: bool) -> Result<()> {
        let mode = held.metadata()?.permissions().mode();
        // Whoever may read it may run it, as `chmod +x` does.
        let mode = if is_given { mode | (mode & READABLE) >> 2 } else { mode & !EXECUTABLE };
        Ok(held.set_permissions(Permissions::from_mode(mode))?)
    }

    fn hold(&self, script: &Path) -> Result<File> {
        Ok(File::open(script)?)
    }

    fn shortcut(&self, _file: &Path) -> Result<Vec<String>> {
        Err(Error::Unavailable)
    }

    fn comment<'a>(&self, line: &'a str) -> Option<&'a str> {
        linux_script::comment(line)
    }

    fn expand(&self, written: &str, script: &Path, home: &Path) -> PathBuf {
        linux_script::expand(written, script, home)
    }

    /// `env` also runs a script without a first line that names its shell. The Python edition knows a port
    /// by this program in `session.json`.
    fn command(&self, script: &Path) -> PortCommand {
        PortCommand { program: "/usr/bin/env".into(), args: vec![script.into()] }
    }

    fn script(&self, program: &PortProgram<'_>) -> String {
        linux_script::text(program)
    }

    /// Libraries often have the bit too.
    fn is_program(&self, file: &Path) -> bool {
        let is_library = file.file_name().is_some_and(|name| name.to_string_lossy().contains(".so"));
        !is_library && fs::metadata(file).is_ok_and(|found| is_executable(&found))
    }

    fn name_fault(&self, _name: &str) -> Option<&'static str> {
        None
    }

    fn command_desk(&self, found: Roots, _args: &[String]) -> Result<PortDesk> {
        Ok(PortDesk::Here { roots: found, is_own_window: false })
    }
}

/// `disk`: the number of its file system. On exFAT, NTFS and most of the network every file has the bit.
fn judged(is_executable: bool, disk: i64) -> PortPermission {
    match is_executable {
        false => PortPermission::NotAllowed,
        true if KEEPS_THE_BIT.contains(&disk) => PortPermission::Allowed,
        true => PortPermission::IfListed,
    }
}

fn is_executable(found: &fs::Metadata) -> bool {
    found.is_file() && found.permissions().mode() & EXECUTABLE != 0
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    fn file(folder: &Path, name: &str, text: &str, mode: u32) -> PathBuf {
        let path = folder.join(name);
        fs::write(&path, text).unwrap();
        fs::set_permissions(&path, Permissions::from_mode(mode)).unwrap();
        path
    }

    // spec 02 R54
    #[test]
    fn a_script_sent_over_the_network_is_not_allowed_until_its_bit_is_set() {
        let folder = tempfile::tempdir().unwrap();
        let script = file(folder.path(), "Game.sh", "#!/bin/sh\n", 0o640);
        assert_eq!(LinuxPorts.permission(&script), Ok(PortPermission::NotAllowed));
        let held = LinuxPorts.hold(&script).unwrap();
        LinuxPorts.give_permission(&script, &held, true).unwrap();
        assert_eq!(LinuxPorts.permission(&script), Ok(PortPermission::Allowed));
        assert_eq!(fs::metadata(&script).unwrap().permissions().mode() & 0o777, 0o750);
        LinuxPorts.give_permission(&script, &held, false).unwrap();
        assert_eq!(LinuxPorts.permission(&script), Ok(PortPermission::NotAllowed));
        assert_eq!(LinuxPorts.permission(folder.path()), Ok(PortPermission::NotAllowed));
        assert!(LinuxPorts.permission(&folder.path().join("gone.sh")).is_err());
    }

    // On exFAT every file has the bit: whatever a phone sends would run.
    #[test]
    fn the_bit_says_nothing_on_a_disk_that_does_not_keep_it() {
        const EXFAT: i64 = 0x2011_BAB0;
        const NTFS3: i64 = 0x7366_746e;
        const FUSE: i64 = 0x6573_5546;
        for disk in [EXFAT, NTFS3, FUSE] {
            assert_eq!(judged(true, disk), PortPermission::IfListed);
            assert_eq!(judged(false, disk), PortPermission::NotAllowed);
        }
        assert_eq!(judged(true, 0xEF53), PortPermission::Allowed);
    }

    #[test]
    fn a_file_put_in_the_place_of_the_one_shown_gets_no_permission() {
        let folder = tempfile::tempdir().unwrap();
        let script = file(folder.path(), "Game.sh", "good", 0o644);
        let held = LinuxPorts.hold(&script).unwrap();
        fs::rename(file(folder.path(), "sent", "evil", 0o644), &script).unwrap();
        LinuxPorts.give_permission(&script, &held, true).unwrap();
        assert_eq!(LinuxPorts.permission(&script), Ok(PortPermission::NotAllowed));
    }

    #[test]
    fn the_text_of_a_script_really_starts_the_program() {
        let folder = tempfile::tempdir().unwrap();
        let game = folder.path().join("ports/It's 100% \"mine\"");
        fs::create_dir_all(&game).unwrap();
        file(&game, "a game", "#!/bin/sh\necho \"$1\" > \"$PWD/ran\"\n", 0o755);
        let program = PortProgram {
            folder: Path::new("ports/It's 100% \"mine\""),
            entry: "a game",
            args: "--full",
            saves: &[],
        };
        // Without its first line, as a person may write it.
        let text = LinuxPorts.script(&program).replace("#!/bin/sh\n", "");
        let script = file(folder.path(), "Game.sh", &text, 0o755);
        let PortCommand { program, args } = LinuxPorts.command(&script);
        assert!(Command::new(program).args(args).status().unwrap().success());
        assert_eq!(fs::read_to_string(game.join("ran")).unwrap(), "--full\n");
    }

    #[test]
    fn a_library_is_no_program() {
        let folder = tempfile::tempdir().unwrap();
        assert!(LinuxPorts.is_program(&file(folder.path(), "game", "", 0o755)));
        assert!(!LinuxPorts.is_program(&file(folder.path(), "libx.so.1", "", 0o755)));
        assert!(!LinuxPorts.is_program(&file(folder.path(), "readme", "", 0o644)));
        assert!(!LinuxPorts.is_program(folder.path()));
    }
}
