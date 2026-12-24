//! The PC the steps change: where its files are, and how they ask its programs. A test gives a folder and the
//! fake system.

use std::{
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::Duration,
};

use anyhow::{Context, Result, bail};
use platform::Answer;

use crate::{
    command::command,
    settings::Settings,
    system::{Said, Say, SystemSetup},
};

/// `systemctl`, `udevadm`, `getent`...
const SHORT: Duration = Duration::from_secs(90);

#[derive(Clone)]
pub struct Pc {
    pub system: Arc<dyn SystemSetup>,
    /// `/`, or the folder of a test.
    folder: PathBuf,
}

impl Pc {
    pub fn new(system: Arc<dyn SystemSetup>) -> Self {
        Self { system, folder: PathBuf::from("/") }
    }

    #[cfg(test)]
    pub fn at(system: Arc<dyn SystemSetup>, folder: &Path) -> Self {
        Self { system, folder: folder.to_owned() }
    }

    /// `path` is a full one.
    pub fn file(&self, path: &str) -> PathBuf {
        self.folder.join(path.trim_start_matches('/'))
    }

    /// Whether this program can be started, by the name it has on Arch Linux.
    pub fn has(&self, program: &str) -> bool {
        self.file(&format!("/usr/bin/{program}")).exists()
    }

    /// `None`: there is no such file.
    pub fn read(&self, path: &str) -> Result<Option<Vec<u8>>> {
        match fs::read(self.file(path)) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error).with_context(|| path.to_owned()),
        }
    }

    pub fn text(&self, path: &str) -> Result<Option<String>> {
        Ok(self.read(path)?.map(|bytes| String::from_utf8_lossy(&bytes).into_owned()))
    }

    /// `program`: its name in `/usr/bin`, where Arch Linux has them all.
    pub fn ask(&self, program: &str, arguments: &[&str]) -> Result<Answer> {
        self.ask_for(program, arguments, SHORT, &mut |_| {})
    }

    pub fn ask_for(
        &self,
        program: &str,
        arguments: &[&str],
        limit: Duration,
        on_line: &mut dyn FnMut(&str),
    ) -> Result<Answer> {
        self.system.run(&mut plain(program, arguments)?, limit, on_line)
    }

    /// The same, and its refusal is an error.
    pub fn must(&self, program: &str, arguments: &[&str]) -> Result<Answer> {
        accepted(program, arguments, self.ask(program, arguments)?)
    }

    /// The same for something that takes minutes, whose lines are shown.
    pub fn must_for(&self, program: &str, arguments: &[&str], limit: Duration, say: Say) -> Result<()> {
        let answer = self.ask_for(program, arguments, limit, &mut |line| say(Said::Line(line.to_owned())))?;
        accepted(program, arguments, answer).map(drop)
    }

    /// In the player's account.
    pub fn ask_as_player(&self, settings: &Settings, program: &str, arguments: &[&str]) -> Result<Answer> {
        let mut command = self.system.as_player(settings, plain(program, arguments)?);
        self.system.run(&mut command, SHORT, &mut |_| {})
    }

    pub fn is_on_at_start(&self, unit: &str) -> bool {
        self.ask("systemctl", &["is-enabled", "--quiet", unit]).is_ok_and(|answer| answer.is_success())
    }

    pub fn runs(&self, unit: &str) -> bool {
        self.ask("systemctl", &["is-active", "--quiet", unit]).is_ok_and(|answer| answer.is_success())
    }
}

/// Its answers are read, so they must be in one language.
fn plain(program: &str, arguments: &[&str]) -> Result<Command> {
    let mut command = command(&Path::new("/usr/bin").join(program))?;
    command.args(arguments).env("LC_ALL", "C.UTF-8");
    Ok(command)
}

fn accepted(program: &str, arguments: &[&str], answer: Answer) -> Result<Answer> {
    if answer.is_success() {
        return Ok(answer);
    }
    bail!("{program} {}: {}", arguments.first().copied().unwrap_or_default(), answer.complaint())
}

/// Puts the settings in a file of `install/linux/`.
///
/// # Errors
/// A folder or a name that would write a second order in a unit or in the rules of sudo. One of a former
/// install was never checked.
pub fn fill(template: &str, settings: &Settings) -> Result<String> {
    let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || b"_/.@+-".contains(&byte);
    let (root, data) = (settings.root.to_string_lossy(), settings.data.to_string_lossy());
    for text in [&*root, &*data, &settings.player] {
        if text.is_empty() || !text.bytes().all(is_plain) {
            bail!("'{text}' holds a character that no service of this PC can carry");
        }
    }
    let is_console = settings.mode == crate::settings::Mode::Console;
    Ok(template
        .replace("@ROOT@", &root)
        .replace("@DATA@", &data)
        .replace("@PLAYER@", &settings.player)
        .replace("@PORT@", &settings.port.to_string())
        .replace("@LAN_PORT@", &settings.lan_port.to_string())
        .replace("@CONSOLE_MODE@", if is_console { "1" } else { "0" }))
}

/// Whether nobody but root, or this account in a test, can put something else at this place.
pub fn refuse_a_place_of_others(path: &Path) -> Result<()> {
    let me = rustix::process::geteuid().as_raw();
    // The tests run in a namespace, where root's folders have the number of nobody.
    let is_trusted = |uid: u32| [0, me].contains(&uid) || (cfg!(test) && uid == 65534);
    for place in path.ancestors() {
        let found = fs::symlink_metadata(place).with_context(|| place.display().to_string())?;
        // In a folder with this bit, as /tmp, only the owner of a file can move it.
        let is_shared = found.is_dir() && found.mode() & 0o1000 != 0;
        if !is_trusted(found.uid())
            || (found.mode() & 0o022 != 0 && !is_shared)
            || found.file_type().is_symlink()
        {
            bail!(
                "{} can be replaced by another account than root, and a part of GameCore runs as root: uninstall GameCore, then install it in /opt/GameCore",
                place.display()
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;
    use crate::linux::testing::settings;

    #[test]
    fn a_name_that_would_write_a_second_order_is_refused() {
        let mut settings = settings(Path::new("/x"));
        assert_eq!(fill("@ROOT@ @PORT@ @CONSOLE_MODE@", &settings).unwrap(), "/x/program 8765 1");
        settings.root = "/opt/Game Core".into();
        assert!(fill("@ROOT@", &settings).is_err());
        settings.root = "/opt/GameCore\nExecStart=/evil".into();
        assert!(fill("", &settings).is_err());
    }

    // spec 07 R47
    #[test]
    fn a_program_somebody_else_may_replace_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("bin/tool");
        fs::create_dir(folder.path().join("bin")).unwrap();
        fs::write(&program, "").unwrap();
        refuse_a_place_of_others(&program).unwrap();
        fs::set_permissions(folder.path().join("bin"), fs::Permissions::from_mode(0o775)).unwrap();
        assert!(refuse_a_place_of_others(&program).unwrap_err().to_string().contains("/bin can be replaced"));
        fs::set_permissions(folder.path().join("bin"), fs::Permissions::from_mode(0o755)).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o666)).unwrap();
        assert!(refuse_a_place_of_others(&program).is_err());
        let link = folder.path().join("link");
        std::os::unix::fs::symlink("/usr/bin", &link).unwrap();
        assert!(refuse_a_place_of_others(&link).is_err());
    }
}
