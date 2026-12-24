//! The three folders of GameCore: the program's, the player's, and the installer's own notes.
//! The only module that reads the variables naming them. Spec 01 §3.1.

use std::{
    env,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};

use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Roots {
    /// The program. Read only once installed.
    pub root: PathBuf,
    /// Everything the player owns.
    pub data: PathBuf,
    /// The record of the installation, which only an administrator writes.
    pub state: PathBuf,
    pub home: PathBuf,
}

impl Roots {
    pub fn find() -> Self {
        let program = env::current_exe().unwrap_or_default();
        Self::from(|name| env::var_os(name), &program, env::home_dir().unwrap_or_default())
    }

    fn from(variable: impl Fn(&str) -> Option<OsString>, program: &Path, home: PathBuf) -> Self {
        // An empty variable is one an addon passed on without having it.
        let folder = |name| variable(name).filter(|value| !value.is_empty()).map(PathBuf::from);
        let root = folder("GAMECORE_PATH").unwrap_or_else(|| folder_with_version(program));
        let state = if cfg!(windows) {
            folder("ProgramData").unwrap_or_else(|| PathBuf::from(r"C:\ProgramData")).join("GameCore")
        } else {
            PathBuf::from("/var/lib/gamecore")
        };
        let data = folder("GAMECORE_DATA")
            .or_else(|| installed_data(&state.join("install-manifest.json"), &root))
            // Old Linux installs keep their data in the program folder.
            .unwrap_or_else(|| root.clone());
        Self { root, data, state, home }
    }
}

/// The player's folder by the installer's record, for a command typed in a terminal: only the services are
/// given the variables. `None`: the record is of another folder than `root`, as for a checkout.
fn installed_data(record: &Path, root: &Path) -> Option<PathBuf> {
    let bytes = fs::read(record).ok()?;
    // The PowerShell installer began its files with a mark.
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    let record: Value = serde_json::from_slice(bytes).ok()?;
    let settings = record.get("settings")?;
    let folder = |name| settings.get(name)?.as_str().filter(|path| !path.is_empty()).map(Path::new);
    let is_this_one = folder("CodeRoot")?.canonicalize().ok()? == root.canonicalize().ok()?;
    folder("DataRoot").filter(|_| is_this_one).map(Path::to_owned)
}

/// The nearest folder above the program that holds `VERSION`: the installed folder, or the checkout.
fn folder_with_version(program: &Path) -> PathBuf {
    let above = program.ancestors().skip(1);
    let found = above.clone().find(|folder| folder.join("VERSION").is_file());
    found.or(above.into_iter().next()).unwrap_or(Path::new("")).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roots(variables: &[(&str, &str)], program: &Path) -> Roots {
        let value = |name: &str| variables.iter().find(|(known, _)| *known == name).map(|(_, v)| v.into());
        Roots::from(value, program, PathBuf::from("/home/player"))
    }

    // spec 01 R26
    #[test]
    fn without_a_data_folder_everything_is_in_the_program_folder() {
        let found = roots(&[("GAMECORE_PATH", "/opt/GameCore")], Path::new("/x/gamecore"));
        assert_eq!((found.root, found.data), ("/opt/GameCore".into(), "/opt/GameCore".into()));
        let empty = [("GAMECORE_PATH", "/opt/GameCore"), ("GAMECORE_DATA", "")];
        assert_eq!(roots(&empty, Path::new("/x/gamecore")).data, Path::new("/opt/GameCore"));
    }

    // spec 01 R26
    #[test]
    fn a_data_folder_moves_the_data_and_not_the_program() {
        let both = [("GAMECORE_PATH", "/opt/GameCore"), ("GAMECORE_DATA", "/userdata")];
        let found = roots(&both, Path::new("/x/gamecore"));
        assert_eq!((found.root, found.data), ("/opt/GameCore".into(), "/userdata".into()));
    }

    #[test]
    fn the_program_finds_the_folder_it_was_installed_in() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("VERSION"), "v1.0.0\n").unwrap();
        fs::create_dir(folder.path().join("bin")).unwrap();
        let program = folder.path().join("bin").join("gamecore");
        assert_eq!(roots(&[], &program).root, folder.path());
    }

    #[test]
    fn a_command_typed_by_hand_finds_the_player_s_folder_in_the_record() {
        let folder = tempfile::tempdir().unwrap();
        let (root, record) = (folder.path().join("code"), folder.path().join("install-manifest.json"));
        fs::create_dir(&root).unwrap();
        assert_eq!(installed_data(&record, &root), None);
        let write = |code: &Path| {
            let settings = serde_json::json!({"settings": {"CodeRoot": code, "DataRoot": "/userdata"}});
            fs::write(&record, format!("\u{feff}{settings}")).unwrap();
        };
        write(&root);
        assert_eq!(installed_data(&record, &root), Some("/userdata".into()));
        write(folder.path());
        assert_eq!(installed_data(&record, &root), None);
    }
}
