//! Windows: portable programs, each in its folder of `emulators\`.

use std::{
    env,
    fs::OpenOptions,
    os::windows::{fs::OpenOptionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

use windows::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SHARING_VIOLATION},
        Storage::FileSystem::FILE_SHARE_READ,
        System::{
            Registry::{HKEY_CURRENT_USER, REG_QWORD, RRF_RT_REG_QWORD, RegGetValueW, RegSetKeyValueW},
            Threading::CREATE_NO_WINDOW,
        },
    },
    core::HSTRING,
};

use crate::{
    Answer, Error, Launcher, LauncherError, Places, Programs, Result, SdlVersion, command, split_words,
};

#[derive(Default)]
pub struct WindowsPrograms;

impl Programs for WindowsPrograms {
    fn set_registry_flags(&self, key: &str, name: &str, flags: u64) -> Result<()> {
        let (key, name) = (HSTRING::from(key), HSTRING::from(name));
        let mut value = 0_u64;
        let mut size = size_of::<u64>() as u32;
        // SAFETY: the flag lets only a QWORD be written, and `value` and `size` live until the call returns.
        let answer = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                &key,
                &name,
                RRF_RT_REG_QWORD,
                None,
                Some((&raw mut value).cast()),
                Some(&raw mut size),
            )
        };
        if answer != ERROR_FILE_NOT_FOUND {
            answer.ok().map_err(Error::other)?;
            if value & flags == flags {
                return Ok(());
            }
        }
        let new = value | flags;
        // SAFETY: `new` is a QWORD and lives until the call returns. The key is made when there is none.
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                &key,
                &name,
                REG_QWORD.0,
                Some((&raw const new).cast()),
                size_of::<u64>() as u32,
            )
        }
        .ok()
        .map_err(Error::other)
    }

    fn expand(&self, text: &str, places: &Places) -> String {
        [
            ("@EMULATORS@", &places.data.join("emulators")),
            ("@GAMECORE_DATA@", &places.data),
            ("@GAMECORE_PATH@", &places.root),
            ("@HOME@", &places.home),
        ]
        .iter()
        .fold(text.to_owned(), |text, (token, folder)| text.replace(token, &folder.to_string_lossy()))
    }

    fn launcher(
        &self,
        path: &str,
        args: &str,
        places: &Places,
    ) -> std::result::Result<Launcher, LauncherError> {
        let args = split_words(args, false).ok_or(LauncherError::BadArguments)?;
        let written = self.expand(path, places);
        let program = if written.contains(['/', '\\']) {
            // Collected again: a pack writes `/`, and not every program can read it in its own name.
            Some(places.root.join(written).components().collect::<PathBuf>()).filter(|path| path.is_file())
        } else {
            on_path(&written)
        };
        Ok(Launcher {
            program: program.ok_or(LauncherError::NotInstalled)?,
            args: args.iter().map(|word| self.expand(word, places)).collect(),
        })
    }

    fn is_launcher_there(&self, path: &str) -> bool {
        if path.contains(['/', '\\']) { Path::new(path).exists() } else { on_path(path).is_some() }
    }

    fn installed_app(&self, _app_ids: &[String]) -> Result<Option<String>> {
        Err(Error::Unavailable)
    }

    fn is_being_written(&self, path: &Path) -> bool {
        let alone = OpenOptions::new().read(true).share_mode(FILE_SHARE_READ.0).open(path);
        alone.is_err_and(|error| error.raw_os_error() == Some(ERROR_SHARING_VIOLATION.0.cast_signed()))
    }

    fn safe_file_name(&self, name: &str) -> String {
        let is_refused = |letter: char| r#"<>:"/\|?*"#.contains(letter) || letter < ' ';
        let name = name.replace(is_refused, "_");
        let name = match name.trim_end_matches([' ', '.']) {
            "" => "_",
            name => name,
        };
        let (stem, end) = name.split_at(name.find('.').unwrap_or(name.len()));
        if is_device(stem) { format!("{stem}_{end}") } else { name.to_owned() }
    }

    fn sdl_library(&self, launcher: &Launcher, version: SdlVersion) -> Result<Option<PathBuf>> {
        let name = match version {
            SdlVersion::Sdl2 => "SDL2.dll",
            SdlVersion::Sdl3 => "SDL3.dll",
        };
        Ok(Some(launcher.program.with_file_name(name)).filter(|path| path.is_file()))
    }

    fn run_unseen(&self, launcher: &Launcher, limit: Duration) -> Result<Answer> {
        let mut command = Command::new(&launcher.program);
        command.args(&launcher.args).creation_flags(CREATE_NO_WINDOW.0);
        if let Some(folder) = launcher.program.parent() {
            command.current_dir(folder);
        }
        command::ask(&mut command, limit)
    }

    fn running_apps(&self) -> Result<Vec<String>> {
        Err(Error::Unavailable)
    }
}

/// Names that open a device whatever their extension.
fn is_device(stem: &str) -> bool {
    let stem = stem.to_ascii_uppercase();
    let is_numbered = ["COM", "LPT"]
        .iter()
        .any(|port| stem.strip_prefix(port).is_some_and(|number| matches!(number.as_bytes(), [b'1'..=b'9'])));
    is_numbered || matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
}

fn on_path(name: &str) -> Option<PathBuf> {
    if name.is_empty() {
        return None;
    }
    let endings = env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_owned());
    let names: Vec<String> = if Path::new(name).extension().is_some() {
        vec![name.to_owned()]
    } else {
        endings.split(';').map(|ending| format!("{name}{ending}")).collect()
    };
    let folders = env::var_os("PATH")?;
    env::split_paths(&folders)
        .flat_map(|folder| names.iter().map(move |name| folder.join(name)))
        .find(|path| path.is_file())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn places(data: &Path) -> Places {
        Places {
            root: r"C:\Program Files\GameCore".into(),
            data: data.into(),
            home: r"C:\x".into(),
            app_ids: Vec::new(),
        }
    }

    #[test]
    fn a_program_of_the_emulators_folder_is_started_with_its_words() {
        let data = tempfile::Builder::new().prefix("a player").tempdir().unwrap();
        let folder = data.path().join(r"emulators\ppsspp");
        fs::create_dir_all(&folder).unwrap();
        let path = "@EMULATORS@/ppsspp/PPSSPPWindows64.exe";
        let ask = |args| WindowsPrograms.launcher(path, args, &places(data.path()));
        assert_eq!(ask(""), Err(LauncherError::NotInstalled));

        fs::write(folder.join("PPSSPPWindows64.exe"), "").unwrap();
        fs::write(folder.join("SDL2.dll"), "").unwrap();
        let launcher = ask(r#"-f "@GAMECORE_DATA@\x y""#).unwrap();
        assert_eq!(launcher.program, folder.join("PPSSPPWindows64.exe"));
        assert_eq!(launcher.args, ["-f".to_owned(), format!(r"{}\x y", data.path().display())]);
        let library = WindowsPrograms.sdl_library(&launcher, SdlVersion::Sdl2).unwrap();
        assert_eq!(library, Some(folder.join("SDL2.dll")));
        assert_eq!(WindowsPrograms.sdl_library(&launcher, SdlVersion::Sdl3).unwrap(), None);
        assert_eq!(ask("'x"), Err(LauncherError::BadArguments));
    }

    #[test]
    fn a_name_is_one_windows_accepts() {
        let names = [
            ("a: b?.srm", "a_ b_.srm"),
            ("nul.txt", "nul_.txt"),
            ("COM1", "COM1_"),
            ("x. ", "x"),
            ("..", "_"),
        ];
        for (name, accepted) in names {
            assert_eq!(WindowsPrograms.safe_file_name(name), accepted);
        }
        assert_eq!(WindowsPrograms.safe_file_name("COM0.txt"), "COM0.txt");
    }

    #[test]
    fn a_file_another_handle_writes_is_seen() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("x.sav");
        let writer = fs::File::create(&path).unwrap();
        assert!(WindowsPrograms.is_being_written(&path));
        drop(writer);
        assert!(!WindowsPrograms.is_being_written(&path));
    }
}
