//! What the first lines of a script declare, in comments:
//!
//! ```text
//! # gamecore-saves: ~/.local/share/bbport/savedata
//! # gamecore-ready-log: ../../ports/Uncharted/log.txt
//! # gamecore-ready-match: Loading level
//! ```

use std::path::{Component, Path, PathBuf};

use platform::{Ports, files};
use sha1::{Digest, Sha1};

use super::permission::hex;
use crate::packs::{HandOver, Ready};

/// A script is not read past them.
const LINES: usize = 40;
/// The longest wait for what the script declares. A port that declares nothing has more: `launch` decides it.
const READY_TIMEOUT_SEC: u32 = 90;

pub struct Header<'a> {
    ports: &'a dyn Ports,
    script: &'a Path,
    home: &'a Path,
    comments: Vec<String>,
}

impl<'a> Header<'a> {
    pub fn read(ports: &'a dyn Ports, script: &'a Path, home: &'a Path, text: &[u8]) -> Self {
        // Notepad writes this mark in front of UTF-8.
        let text = String::from_utf8_lossy(text.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(text));
        let comments = text.lines().take(LINES).filter_map(|line| ports.comment(line));
        Self { ports, script, home, comments: comments.map(str::to_owned).collect() }
    }

    fn values(&self, tag: &str) -> impl Iterator<Item = &str> {
        self.comments
            .iter()
            .filter_map(move |text| text.strip_prefix(tag)?.strip_prefix(':'))
            .map(str::trim)
            .filter(|value| !value.is_empty())
    }

    fn folder(&self, written: &str) -> PathBuf {
        normal(&self.ports.expand(written, self.script, self.home))
    }

    /// The folders of saves, absolute, in their order. Their spelling names the folders of the other profiles.
    pub fn saves(&self) -> Vec<PathBuf> {
        let mut folders: Vec<PathBuf> = Vec::new();
        for folder in self.values("gamecore-saves").map(|written| self.folder(written)) {
            let identity = files::path_identity(&folder);
            if !folders.iter().any(|known| files::path_identity(known) == identity) {
                folders.push(folder);
            }
        }
        folders
    }

    /// What says that the game draws: a line of its log, or its window. `None`: nothing is declared.
    pub fn ready(&self) -> Option<Ready> {
        let first = |tag| self.values(tag).next();
        let mut ready = Ready { timeout_sec: Some(READY_TIMEOUT_SEC), ..Ready::default() };
        if let (Some(log), Some(pattern)) = (first("gamecore-ready-log"), first("gamecore-ready-match")) {
            ready.log = Some(self.folder(log).to_string_lossy().into_owned());
            ready.pattern = Some(pattern.to_owned());
        } else {
            let classes = first("gamecore-ready-window")?.split(',').map(str::trim);
            ready.wm_class = classes.filter(|class| !class.is_empty()).map(str::to_owned).collect();
            if ready.wm_class.is_empty() {
                return None;
            }
        }
        ready.hand_over = match first("gamecore-ready-handover") {
            Some("painted") => Some(HandOver::Painted),
            Some("black") => Some(HandOver::Black),
            _ => None,
        };
        if ready.hand_over.is_some() {
            let seconds = first("gamecore-ready-handover-sec").and_then(|text| text.parse::<f64>().ok());
            ready.hand_over_sec =
                seconds.filter(|it| it.is_finite() && *it >= 0.0).map(|it| it.ceil() as u32);
        }
        Some(ready)
    }
}

/// The folder of a profile for the saves of a port: `<name>-<hash>`. Two ports that save in a folder named
/// `saves` get one each, and scripts that declare the same folder share it. The names are on the players' disks.
pub fn save_folder_name(folder: &Path) -> String {
    let hash = hex(&Sha1::digest(files::path_identity(folder).as_bytes()));
    let name = folder.file_name().unwrap_or_default().to_string_lossy();
    format!("{name}-{}", hash.get(..8).unwrap_or_default())
}

/// Without `.` and `..`, by the text alone: a link on the way is not followed.
pub fn normal(path: &Path) -> PathBuf {
    let mut normal = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => match normal.components().next_back() {
                Some(Component::Normal(_)) => {
                    normal.pop();
                }
                Some(Component::RootDir | Component::Prefix(_)) => {}
                _ => normal.push(part),
            },
            _ => normal.push(part),
        }
    }
    normal
}

#[cfg(test)]
mod tests {
    use platform::Os;

    use super::*;
    use crate::server::testing::TestServer;

    fn read<T>(system: Os, text: &str, look: impl FnOnce(Header<'_>) -> T) -> T {
        let server = TestServer::on(system);
        let script = Path::new("/data/emu/rpcs3/U.sh");
        look(Header::read(&*server.app.machine.ports, script, Path::new("/home/player"), text.as_bytes()))
    }

    fn saves(system: Os, text: &str) -> Vec<String> {
        let folders = read(system, text, |header| header.saves());
        folders.iter().map(|folder| folder.to_string_lossy().replace('\\', "/")).collect()
    }

    // spec 02 R62
    #[test]
    fn the_header_declares_folders_of_the_home_absolute_and_relative() {
        let text = "#!/bin/sh\n# gamecore-saves: ~/.local/share/bbport/savedata\n# gamecore-saves: @HOME@/saves\n\
                    # gamecore-saves: /abs/Saves\n# gamecore-saves: ../ports/U/./save\n# gamecore-saves: /abs/Saves\n";
        let expected = [
            "/home/player/.local/share/bbport/savedata",
            "/home/player/saves",
            "/abs/Saves",
            "/data/emu/ports/U/save",
        ];
        assert_eq!(saves(Os::Linux, text), expected);
        let text = "\u{feff}rem gamecore-saves: \"%APPDATA%/U\"\r\n:: gamecore-saves: ~/s\r\n";
        assert_eq!(saves(Os::Windows, text), ["/home/player/AppData/Roaming/U", "/home/player/s"]);
    }

    // spec 02 R62
    #[cfg(target_os = "windows")]
    #[test]
    fn one_folder_written_in_two_cases_is_one_folder() {
        let text = "rem gamecore-saves: C:\\G\\Saves\r\nrem gamecore-saves: c:/g/saves\r\n";
        assert_eq!(saves(Os::Windows, text), ["C:/G/Saves"]);
    }

    // spec 02 R62
    #[test]
    fn what_is_no_declaration_declares_nothing() {
        let late = "#\n".repeat(LINES) + "# gamecore-saves: s";
        for text in ["", "echo gamecore-saves: s", "# see gamecore-saves: s", "# gamecore-saves:", &late] {
            assert_eq!(saves(Os::Linux, text), [""; 0], "{text}");
        }
        let last = "#\n".repeat(LINES - 1) + "# gamecore-saves: s";
        assert_eq!(saves(Os::Linux, &last), ["/data/emu/rpcs3/s"]);
    }

    // spec 02 R63
    #[test]
    fn the_folders_of_the_profiles_keep_the_names_of_the_present_edition() {
        // Computed by its `profile_folder_name`.
        #[cfg(target_os = "linux")]
        let names = [
            ("/home/player/.local/share/bbport/savedata", "savedata-c7b56092"),
            ("/data/ports/Été/saves", "saves-696332d5"),
            ("/data/ports/été/saves", "saves-1fb0dad5"),
        ];
        #[cfg(target_os = "windows")]
        let names = [
            (r"C:\Users\Player\AppData\Roaming\Été", "Été-97ac28aa"),
            (r"c:\users\player/appdata\roaming\ÉTÉ", "ÉTÉ-97ac28aa"),
        ];
        for (folder, name) in names {
            assert_eq!(save_folder_name(Path::new(folder)), name);
        }
    }

    #[test]
    fn a_path_is_made_plain_by_its_text() {
        for (path, plain) in [
            ("/a/../../b", "/b"),
            ("../a/..", ".."),
            ("../../a", "../../a"),
            ("a/./b/", "a/b"),
            ("/a//b", "/a/b"),
        ] {
            assert_eq!(normal(Path::new(path)), Path::new(plain), "{path}");
        }
    }

    #[test]
    fn the_script_says_when_its_game_draws() {
        let ready = |text: &str| read(Os::Linux, text, |header| header.ready());
        assert_eq!(ready("# gamecore-ready-log: x.log"), None);
        assert_eq!(ready("# gamecore-ready-window: ,"), None);
        assert_eq!(ready("# gamecore-ready-handover: black"), None);

        let log = "# gamecore-ready-log: ../x.log\n# gamecore-ready-match: Level [0-9]+\n\
                   # gamecore-ready-window: ignored\n# gamecore-ready-handover: black\n\
                   # gamecore-ready-handover-sec: 7.5";
        let found = ready(log).unwrap();
        assert_eq!(found.log.unwrap().replace('\\', "/"), "/data/emu/x.log");
        assert_eq!(found.pattern.as_deref(), Some("Level [0-9]+"));
        assert!(found.wm_class.is_empty());
        assert_eq!((found.hand_over, found.hand_over_sec), (Some(HandOver::Black), Some(8)));
        assert_eq!(found.timeout_sec, Some(90), "a port that declares nothing has 180");

        let window = "# gamecore-ready-window: Game, game.x86\n# gamecore-ready-handover: later\n\
                      # gamecore-ready-handover-sec: 7";
        let found = ready(window).unwrap();
        assert_eq!(found.wm_class, ["Game", "game.x86"]);
        assert_eq!((found.hand_over, found.hand_over_sec), (None, None));
        let odd = "# gamecore-ready-window: g\n# gamecore-ready-handover: painted\n# gamecore-ready-handover-sec: soon";
        assert_eq!(ready(odd).unwrap().hand_over_sec, None);
    }
}
