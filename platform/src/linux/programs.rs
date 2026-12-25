//! Linux: Flatpak applications and programs of the system.

use std::{
    collections::{BTreeSet, HashMap},
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use super::session;
use crate::{
    Answer, Error, Launcher, LauncherError, Places, Programs, Result, SdlVersion, command, flatpak_app,
    split_words,
};

const APP_ID: &str = "@APPID@";
/// A launch waits for this answer.
const LIST_LIMIT: Duration = Duration::from_secs(2);
const INFO_LIMIT: Duration = Duration::from_secs(8);
/// It ends with us, and sees no screen.
const NO_SCREEN: [&str; 4] =
    ["--die-with-parent", "--nosocket=x11", "--nosocket=fallback-x11", "--nosocket=wayland"];
/// Where a runtime keeps its libraries.
const RUNTIME_FOLDERS: [&str; 2] = ["files/lib/x86_64-linux-gnu", "files/lib"];

pub struct LinuxPrograms {
    flatpak: fn() -> Command,
    /// What the last list that could be read gave. `None`: never read.
    installed: Mutex<Option<BTreeSet<String>>>,
    /// Successes only: a repository that is locked for a moment must not cost a whole session.
    libraries: Mutex<HashMap<(String, SdlVersion), PathBuf>>,
}

impl Default for LinuxPrograms {
    fn default() -> Self {
        Self {
            flatpak: || session::command("flatpak"),
            installed: Mutex::default(),
            libraries: Mutex::default(),
        }
    }
}

impl Programs for LinuxPrograms {
    fn set_registry_flags(&self, _key: &str, _name: &str, _flags: u64) -> Result<()> {
        Ok(())
    }

    fn expand(&self, text: &str, places: &Places) -> String {
        let mut text = [
            ("@GAMECORE_DATA@", &places.data),
            ("@GAMECORE_PATH@", &places.root),
            ("@EMULATORS@", &places.data.join("emulators")),
            ("@HOME@", &places.home),
        ]
        .iter()
        .fold(text.to_owned(), |text, (token, folder)| text.replace(token, &folder.to_string_lossy()));
        if text.contains("@FLATPAK_")
            && let Some(app) = self.app_of(&places.app_ids)
        {
            let folder = places.home.join(".var/app").join(app);
            for (token, name) in
                [("@FLATPAK_CONFIG@", "config"), ("@FLATPAK_DATA@", "data"), ("@FLATPAK_CACHE@", "cache")]
            {
                text = text.replace(token, &folder.join(name).to_string_lossy());
            }
        }
        text
    }

    fn launcher(
        &self,
        path: &str,
        args: &str,
        places: &Places,
    ) -> std::result::Result<Launcher, LauncherError> {
        let mut args = split_words(args, true).ok_or(LauncherError::BadArguments)?;
        if args.iter().any(|word| word.contains(APP_ID)) {
            let app = match self.installed_app(&places.app_ids) {
                Ok(found) => found,
                Err(error) => {
                    log::warn!("flatpak: the list of applications cannot be read: {error}");
                    self.app_of(&places.app_ids)
                }
            };
            let app = app.ok_or(LauncherError::NotInstalled)?;
            args = args.iter().map(|word| word.replace(APP_ID, &app)).collect();
        }
        let args = args.iter().map(|word| self.expand(word, places)).collect();
        let written = self.expand(path, places);
        let program = if written.contains('/') {
            Some(places.root.join(written)).filter(|path| path.is_file())
        } else {
            on_path(&written)
        };
        Ok(Launcher { program: program.ok_or(LauncherError::NotInstalled)?, args })
    }

    fn is_launcher_there(&self, path: &str) -> bool {
        // Without Flatpak itself every tile would lose its launcher, for a program that is easily put back.
        path == "flatpak"
            || if path.contains('/') { Path::new(path).exists() } else { on_path(path).is_some() }
    }

    fn installed_app(&self, app_ids: &[String]) -> Result<Option<String>> {
        if app_ids.is_empty() {
            return Ok(None);
        }
        let mut list = (self.flatpak)();
        let answer = command::ask(list.args(["list", "--app", "--columns=application"]), LIST_LIMIT)?;
        if !answer.is_success() {
            return Err(Error::other(answer.complaint()));
        }
        let lines = answer.stdout.lines().map(|line| line.trim().to_owned());
        let installed: BTreeSet<String> = lines.filter(|line| !line.is_empty()).collect();
        let found = app_ids.iter().find(|id| installed.contains(*id)).cloned();
        *locked(&self.installed) = Some(installed);
        Ok(found)
    }

    fn is_being_written(&self, _path: &Path) -> bool {
        false
    }

    fn safe_file_name(&self, name: &str) -> String {
        match name.replace(['/', '\0'], "_") {
            name if matches!(name.as_str(), "" | "." | "..") => "_".to_owned(),
            name => name,
        }
    }

    fn sdl_library(&self, launcher: &Launcher, version: SdlVersion) -> Result<Option<PathBuf>> {
        let system_name = match version {
            SdlVersion::Sdl2 => "libSDL2-2.0.so.0",
            SdlVersion::Sdl3 => "libSDL3.so.0",
        };
        if launcher.program.file_name().is_none_or(|name| name != "flatpak") {
            // The loader finds it.
            return Ok(Some(system_name.into()));
        }
        let Some(app) = flatpak_app(&launcher.args) else { return Ok(None) };
        let key = (app.to_owned(), version);
        // An update moves the folder.
        if let Some(known) = locked(&self.libraries).get(&key).filter(|path| path.is_file()) {
            return Ok(Some(known.clone()));
        }
        let own = match version {
            SdlVersion::Sdl2 => "files/bin/libSDL2.so",
            SdlVersion::Sdl3 => "files/lib/libSDL3.so.0",
        };
        let folder = PathBuf::from(self.about_app("--show-location", app)?);
        let found = if folder.join(own).is_file() {
            Some(folder.join(own))
        } else {
            let runtime = format!("runtime/{}", self.about_app("--show-runtime", app)?);
            let folder = PathBuf::from(self.info("--show-location", &runtime)?);
            let places = RUNTIME_FOLDERS.map(|place| folder.join(place).join(system_name));
            places.into_iter().find(|path| path.is_file())
        };
        if let Some(path) = &found {
            locked(&self.libraries).insert(key, path.clone());
        }
        Ok(found)
    }

    fn run_unseen(&self, launcher: &Launcher, limit: Duration) -> Result<Answer> {
        let mut args = launcher.args.clone();
        let mut command = if launcher.program.file_name().is_some_and(|name| name == "flatpak") {
            // Its rights are written in the application: without these it would find the screen again.
            let at = args.iter().position(|word| word == "run").map_or(0, |at| at + 1);
            args.splice(at..at, NO_SCREEN.map(str::to_owned));
            (self.flatpak)()
        } else {
            let mut command = session::command(&launcher.program.to_string_lossy());
            command.current_dir(launcher.program.parent().unwrap_or(Path::new("/")));
            command
        };
        command::ask(command.args(args).env_remove("DISPLAY").env_remove("WAYLAND_DISPLAY"), limit)
    }

    fn running_apps(&self) -> Result<Vec<String>> {
        let answer = command::ask((self.flatpak)().args(["ps", "--columns=application"]), LIST_LIMIT)?;
        if !answer.is_success() {
            return Err(Error::other(answer.complaint()));
        }
        Ok(answer.stdout.split_whitespace().map(str::to_owned).collect())
    }
}

impl LinuxPrograms {
    /// The application whose folders a pack means: the one that is installed, else the one that would be.
    fn app_of(&self, app_ids: &[String]) -> Option<String> {
        if app_ids.len() > 1 && locked(&self.installed).is_none() {
            // Refused: its first choice then.
            let _ = self.installed_app(app_ids);
        }
        let installed = locked(&self.installed);
        let found = installed.as_ref().and_then(|list| app_ids.iter().find(|id| list.contains(*id)));
        found.or(app_ids.first()).cloned()
    }

    fn info(&self, question: &str, what: &str) -> Result<String> {
        let answer = command::ask((self.flatpak)().args(["info", question, what]), INFO_LIMIT)?;
        if answer.is_success() {
            Ok(answer.stdout.trim().to_owned())
        } else {
            Err(Error::other(answer.complaint()))
        }
    }

    /// Flatpak refuses to answer about an application that has two branches: then of the current one.
    fn about_app(&self, question: &str, app: &str) -> Result<String> {
        self.info(question, app).or_else(|error| match current_branch(app) {
            Some(branch) => self.info(question, &format!("{app}//{branch}")),
            None => Err(error),
        })
    }
}

/// The branch `flatpak run` starts: of the player's installation first.
fn current_branch(app: &str) -> Option<String> {
    let own = env::home_dir().map(|home| home.join(".local/share/flatpak"));
    let places = own.into_iter().chain(Some(PathBuf::from("/var/lib/flatpak")));
    let mut links =
        places.filter_map(|place| fs::read_link(place.join("app").join(app).join("current")).ok());
    links.next()?.file_name().map(|name| name.to_string_lossy().into_owned())
}

fn on_path(name: &str) -> Option<PathBuf> {
    if name.is_empty() {
        return None;
    }
    let folders = env::var_os("PATH")?;
    env::split_paths(&folders).map(|folder| folder.join(name)).find(|path| path.is_file())
}

fn locked<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn programs(flatpak: fn() -> Command) -> LinuxPrograms {
        LinuxPrograms { flatpak, ..LinuxPrograms::default() }
    }

    fn answers(text: &str) -> Command {
        let mut command = Command::new("/bin/echo");
        command.arg(text).env_clear();
        command
    }

    fn second_is_there() -> Command {
        // The arguments of the question are added after the answer, on its last line.
        answers("org.b.B\norg.c.C\n")
    }

    fn cannot_tell() -> Command {
        Command::new("/bin/false")
    }

    fn places(app_ids: &[&str]) -> Places {
        Places {
            root: "/program".into(),
            data: "/data".into(),
            home: "/home/a player".into(),
            app_ids: app_ids.iter().map(|id| (*id).to_owned()).collect(),
        }
    }

    // spec 07 R9, R27; spec 05 R12
    #[test]
    fn the_first_application_that_is_installed_is_started_and_its_folders_are_named() {
        let programs = programs(second_is_there);
        let places = places(&["org.a.A", "org.b.B"]);
        assert_eq!(
            programs.expand("@FLATPAK_CONFIG@/x", &places),
            "/home/a player/.var/app/org.b.B/config/x"
        );
        let launcher = programs.launcher("/bin/sh", "run @APPID@ -f '@HOME@/x'", &places).unwrap();
        assert_eq!(launcher.args, ["run", "org.b.B", "-f", "/home/a player/x"]);
    }

    // spec 07 R27; spec 05 R12
    #[test]
    fn a_list_that_cannot_be_read_is_not_an_empty_one() {
        let unknown = programs(cannot_tell);
        let launcher = unknown.launcher("/bin/sh", "run @APPID@", &places(&["org.a.A", "org.b.B"])).unwrap();
        assert_eq!(launcher.args, ["run", "org.a.A"]);
        assert!(unknown.installed_app(&["org.a.A".to_owned()]).is_err());

        *locked(&unknown.installed) = Some(["org.b.B".to_owned()].into());
        let launcher = unknown.launcher("/bin/sh", "run @APPID@", &places(&["org.a.A", "org.b.B"])).unwrap();
        assert_eq!(launcher.args, ["run", "org.b.B"]);

        let none = programs(second_is_there).launcher("/bin/sh", "run @APPID@", &places(&["org.a.A"]));
        assert_eq!(none, Err(LauncherError::NotInstalled));
    }

    #[test]
    fn a_launcher_without_the_token_asks_nobody() {
        let programs = programs(|| unreachable!("nothing to ask"));
        let launcher =
            programs.launcher("/bin/sh", "--config @GAMECORE_DATA@/x", &places(&["a.b.C"])).unwrap();
        let emulators = places(&[]).data.join("emulators/x");
        assert_eq!(Path::new(&programs.expand("@EMULATORS@/x", &places(&[]))), emulators);
        assert_eq!(
            (launcher.program, launcher.args.join(" ")),
            ("/bin/sh".into(), "--config /data/x".into())
        );
        assert_eq!(programs.launcher("/no/such", "", &places(&[])), Err(LauncherError::NotInstalled));
        assert_eq!(programs.launcher("sh", "'", &places(&[])), Err(LauncherError::BadArguments));
        assert!(programs.launcher("sh", "", &places(&[])).is_ok());
        assert_eq!(programs.launcher("lib/x", "", &places(&[])), Err(LauncherError::NotInstalled));
    }

    #[test]
    fn a_launcher_is_there_by_its_file_or_its_name() {
        let programs = programs(cannot_tell);
        assert!(["/bin/sh", "sh", "flatpak"].iter().all(|path| programs.is_launcher_there(path)));
        assert!(["/no/such", "no-such-program", ""].iter().all(|path| !programs.is_launcher_there(path)));
    }

    #[test]
    fn a_job_without_a_window_is_given_no_screen() {
        let flatpak = programs(|| answers("flatpak"));
        let args = ["run", "org.a.A", "--installfw", "/a b.pup"].map(str::to_owned).to_vec();
        let launcher = Launcher { program: "/usr/bin/flatpak".into(), args };
        let said = flatpak.run_unseen(&launcher, LIST_LIMIT).unwrap().stdout;
        let wanted = "flatpak run --die-with-parent --nosocket=x11 --nosocket=fallback-x11 --nosocket=wayland \
                      org.a.A --installfw /a b.pup";
        assert_eq!(said.trim(), wanted);

        let script = "echo \"[$DISPLAY$WAYLAND_DISPLAY]\"; pwd; exit 3";
        let own = Launcher { program: "/bin/sh".into(), args: vec!["-c".to_owned(), script.to_owned()] };
        let said = flatpak.run_unseen(&own, LIST_LIMIT).unwrap();
        assert_eq!((said.code, said.stdout.starts_with("[]\n")), (Some(3), true));
        let slow = Launcher { program: "/bin/sleep".into(), args: vec!["9".to_owned()] };
        assert_eq!(flatpak.run_unseen(&slow, Duration::from_millis(50)), Err(Error::TimedOut));
    }

    #[test]
    fn what_runs_is_told_or_it_is_an_error() {
        assert_eq!(programs(second_is_there).running_apps().unwrap()[..2], ["org.b.B", "org.c.C"]);
        assert!(programs(cannot_tell).running_apps().is_err());
    }

    #[test]
    fn a_name_stays_a_file_of_its_folder() {
        let programs = LinuxPrograms::default();
        assert_eq!(programs.safe_file_name("a/b: c"), "a_b: c");
        assert_eq!(programs.safe_file_name(".."), "_");
    }

    // spec 06 R20
    #[test]
    fn the_library_is_the_one_of_the_application_then_of_its_runtime_and_never_the_system_s() {
        fn flatpak() -> Command {
            let script = r#"case "$2:$3" in
                --show-location:org.a.Own) echo "$HERE/own" ;;
                --show-location:org.a.Bare) echo "$HERE/bare" ;;
                --show-runtime:org.a.Bare) echo org.kde.Platform/x86_64/6.9 ;;
                --show-location:runtime/org.kde.Platform/x86_64/6.9) echo "$HERE/runtime" ;;
                *) exit 1 ;; esac"#;
            let mut command = Command::new("/bin/sh");
            command.env("HERE", folder()).args(["-c", script, "flatpak"]);
            command
        }
        fn folder() -> PathBuf {
            env::temp_dir().join(format!("gamecore-sdl-{}", std::process::id()))
        }
        let libraries = [
            "own/files/bin/libSDL2.so",
            "runtime/files/lib/x86_64-linux-gnu/libSDL2-2.0.so.0",
            "runtime/files/lib/libSDL3.so.0",
        ];
        for library in libraries.map(|name| folder().join(name)) {
            fs::create_dir_all(library.parent().unwrap()).unwrap();
            fs::write(library, "").unwrap();
        }
        let programs = programs(flatpak);
        let ask = |app: &str, version| {
            let args = ["run", app].map(str::to_owned).to_vec();
            programs.sdl_library(&Launcher { program: "/usr/bin/flatpak".into(), args }, version)
        };
        assert_eq!(ask("org.a.Own", SdlVersion::Sdl2), Ok(Some(folder().join(libraries[0]))));
        assert_eq!(ask("org.a.Bare", SdlVersion::Sdl2), Ok(Some(folder().join(libraries[1]))));
        assert_eq!(ask("org.a.Bare", SdlVersion::Sdl3), Ok(Some(folder().join(libraries[2]))));
        assert!(ask("org.a.Gone", SdlVersion::Sdl2).is_err());
        fs::remove_dir_all(folder()).unwrap();

        let native = Launcher { program: "/usr/bin/retroarch".into(), args: Vec::new() };
        assert_eq!(programs.sdl_library(&native, SdlVersion::Sdl2), Ok(Some("libSDL2-2.0.so.0".into())));
    }
}
