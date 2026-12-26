//! Windows: runs one PC game, and lasts as long as it does.
//!
//! The client of its store is taken into the game first, or started in it, so that the game is born inside:
//! freezing and ending reach it. When the game is gone its client is closed, because what GameCore follows
//! ends only when nothing of it is left.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{self, Command},
    thread,
    time::Duration,
};

use platform::{Machine, Running, SessionTools};

use super::{shortcuts::Shortcut, stores};
use crate::packs::{
    code::steam::hooks::client::{self, BIG_PICTURE, Steam},
    processes::family,
};

const LOOK_EVERY: Duration = Duration::from_secs(1);
/// A store may bring an update first.
const TO_START: u32 = 600;
/// Nothing is left that could start it.
const TO_START_ALONE: u32 = 10;
/// Then the window of Steam is shown: it may be asking something.
const BEFORE_HELP: u32 = 25;
/// A store may start the game again a few seconds later.
const TO_COME_BACK: u32 = 6;
/// Another launcher signs in, then starts the real game.
const TO_HAND_OVER: u32 = 60;
/// Epic and Ubisoft have no way to be asked to leave.
const TO_LEAVE: u32 = 10;

/// Launchers a game opens by itself, and that start it a second time.
const HANDS_OVER: [&str; 5] =
    ["upc.exe", "ubisoftconnect.exe", "eadesktop.exe", "battle.net.exe", "galaxyclient.exe"];
/// They stay behind a game, and are never the game. With those above, `launch.fullscreen.ignore` of the pack.
const CLIENTS: [&str; 14] = [
    "steam.exe",
    "steamwebhelper.exe",
    "steamservice.exe",
    "steamerrorreporter.exe",
    "gameoverlayui.exe",
    "gameoverlayui64.exe",
    "epicgameslauncher.exe",
    "epicwebhelper.exe",
    "eosoverlayrenderer-win64-shipping.exe",
    "galaxyclient helper.exe",
    "eabackgroundservice.exe",
    "uplaywebcore.exe",
    CONSOLE,
    "crashpad_handler.exe",
];
const CONSOLE: &str = "conhost.exe";

pub struct Session<'a> {
    pub machine: &'a Machine,
    pub me: u32,
}

impl Session<'_> {
    /// `false`: the game never started. An error: it cannot.
    pub fn run(&self, entry: &Path) -> Result<bool, String> {
        let has_started = self.play(entry)?;
        self.end_what_stays();
        Ok(has_started)
    }

    fn play(&self, entry: &Path) -> Result<bool, String> {
        let words = |error: platform::Error| error.to_string();
        let tools = &*self.machine.session_tools;
        if entry.extension().is_some_and(|suffix| suffix.eq_ignore_ascii_case("lnk")) {
            // With the arguments and the folder it holds.
            tools.open(entry).map_err(words)?;
            return Ok(self.follow(None, || {}));
        }
        let shortcut = Shortcut::read(entry).ok_or("it is no game of Steam, Epic or Ubisoft")?;
        let number = shortcut.url.rsplit('/').next().unwrap_or_default();
        let id = if shortcut.id.is_empty() { format!("steam:{number}") } else { shortcut.id };
        let game = stores::find(&*self.machine.installers, &id);
        let folder = game.as_ref().map(|game| game.folder.clone());
        if id.starts_with("gog:") {
            let program = game.and_then(|game| game.program).ok_or("this game of GOG is not installed")?;
            let mut command = Command::new(&program.path);
            command.args(&program.args).current_dir(&program.folder);
            command.spawn().map_err(|error| error.to_string())?;
            return Ok(self.follow(folder, || {}));
        }
        if shortcut.url.starts_with("steam:") {
            return self.play_steam(&shortcut.url, folder);
        }
        let client = if shortcut.url.starts_with("com.epic") { "epicgameslauncher.exe" } else { "upc.exe" };
        let running = family(&tools.every_process(), client);
        if !running.is_empty() {
            tools.adopt(&running);
        }
        tools.open(Path::new(&shortcut.url)).map_err(words)?;
        Ok(self.follow(folder, || {}))
    }

    fn play_steam(&self, url: &str, folder: Option<PathBuf>) -> Result<bool, String> {
        let program = client::find(&*self.machine.installers).ok_or("Steam is not installed")?;
        let start = |args: &[&str]| Command::new(&program).args(args).spawn().map(drop);
        let steam = Steam { tools: &*self.machine.session_tools, start: &start };
        if steam.is_running() && !steam.take_in() && !steam.close() {
            return Err("the Steam that was running did not close".to_owned());
        }
        start(&["-silent", url]).map_err(|error| error.to_string())?;
        // A choice about the cloud, or a first start, is asked in Steam's window: Big Picture takes the pad.
        let has_started = self.follow(folder, || drop(start(&[BIG_PICTURE])));
        steam.close();
        Ok(has_started)
    }

    fn follow(&self, folder: Option<PathBuf>, help: impl FnMut()) -> bool {
        // Windows names a program by the real folder, also behind a junction.
        let folder = folder.map(|folder| fs::canonicalize(&folder).unwrap_or(folder));
        let folder = folder.map(|folder| plain(&folder.to_string_lossy())).unwrap_or_default();
        follow(&*self.machine.session_tools, self.me, &folder, help)
    }

    fn end_what_stays(&self) {
        let tools = &*self.machine.session_tools;
        let mut waited = 0;
        loop {
            let running = tools.own_processes();
            let rest: Vec<u32> = left_over(&running, self.me).map(|process| process.pid).collect();
            if rest.is_empty() {
                return;
            }
            if waited >= TO_LEAVE {
                return rest.into_iter().for_each(|pid| tools.end(pid));
            }
            pause();
            waited += 1;
        }
    }
}

/// `gamecore session lutris <file>`, on Windows.
pub fn run(machine: &Machine, entry: &Path) -> process::ExitCode {
    match (Session { machine, me: process::id() }).run(entry) {
        Ok(true) => process::ExitCode::SUCCESS,
        Ok(false) => {
            eprintln!("the game never started");
            process::ExitCode::from(3)
        }
        Err(why) => {
            eprintln!("{why}");
            process::ExitCode::from(2)
        }
    }
}

/// Seconds are counted in looks: a game that is put aside stops this program too.
fn pause() {
    thread::sleep(if cfg!(test) { Duration::ZERO } else { LOOK_EVERY });
}

/// Lower case, `\`, without what Windows puts before a real path.
fn plain(path: &str) -> String {
    let path = path.replace('/', r"\").to_lowercase();
    path.strip_prefix(r"\\?\").unwrap_or(&path).trim_end_matches('\\').to_owned()
}

/// Whether one of these is the game. With its folder known, only what runs from there: a store also starts
/// the installers of what a game needs. Else everything that is no client.
fn has_game(running: &[Running], me: u32, folder: &str) -> bool {
    running.iter().any(|process| {
        let name = process.name.as_str();
        let path = plain(&process.path.to_string_lossy());
        let is_inside =
            folder.is_empty() || path.strip_prefix(folder).is_some_and(|rest| rest.starts_with('\\'));
        process.pid != me
            && !name.is_empty()
            && !HANDS_OVER.contains(&name)
            && !CLIENTS.contains(&name)
            && is_inside
    })
}

fn left_over(running: &[Running], me: u32) -> impl Iterator<Item = &Running> {
    running.iter().filter(move |process| process.pid != me && process.name != CONSOLE)
}

/// How long the game may be missing before it is over.
fn patience(running: &[Running], me: u32, played: u32) -> u32 {
    let hands_over = |process: &Running| HANDS_OVER.contains(&process.name.as_str());
    if left_over(running, me).next().is_none() {
        0
    } else if played < TO_HAND_OVER && left_over(running, me).any(hands_over) {
        TO_HAND_OVER
    } else {
        TO_COME_BACK
    }
}

/// Waits for the game to start, then to end. `false`: it never started.
fn follow(tools: &dyn SessionTools, me: u32, folder: &str, mut help: impl FnMut()) -> bool {
    let mut waited = 0;
    loop {
        let running = tools.own_processes();
        if has_game(&running, me, folder) {
            break;
        }
        let is_alone = left_over(&running, me).next().is_none();
        if waited >= if is_alone { TO_START_ALONE } else { TO_START } {
            return false;
        }
        if waited == BEFORE_HELP {
            help();
        }
        pause();
        waited += 1;
    }
    let (mut played, mut missing) = (0, 0);
    loop {
        pause();
        let running = tools.own_processes();
        if has_game(&running, me, folder) {
            (played, missing) = (played + 1, 0);
            continue;
        }
        missing += 1;
        if missing >= patience(&running, me, played) {
            return true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packs::{code::steam::hooks::client::tests::Scene, processes::tests::process};

    const ME: u32 = 1;
    const GAME: &str = r"C:\Games\Portal 2\portal2.exe";
    const FOLDER: &str = r"c:\games\portal 2";

    fn at(paths: &[&str]) -> Vec<Running> {
        let own = [r"C:\GameCore\bin\gamecore.exe"].into_iter().chain(paths.iter().copied());
        own.zip(ME..).map(|(path, pid)| process(pid, 0, 0, path)).collect()
    }

    /// Whether it started, how many looks were left, and whether help was called.
    fn played(looks: Vec<Vec<Running>>, folder: &str) -> (bool, usize, bool) {
        let scene = Scene::new(looks);
        let mut is_helped = false;
        let has_started = follow(&scene, ME, folder, || is_helped = true);
        let left = scene.looks.lock().unwrap().len();
        (has_started, left, is_helped)
    }

    #[test]
    fn the_game_is_followed_and_not_its_client() {
        let steam = r"C:\Steam\steam.exe";
        let setup = r"C:\Steam\redist\vcredist.exe";
        let looks = [vec![at(&[steam, setup]); 3], vec![at(&[steam, GAME]); 4], vec![at(&[steam])]].concat();
        assert_eq!(played(looks, FOLDER), (true, 1, false));
        // Its folder begins alike, and is another game's.
        let other = r"C:\Games\Portal 2 Demo\x.exe";
        assert_eq!(played(vec![at(&[steam, other])], FOLDER), (false, 1, true));
        assert_eq!(played(vec![at(&[])], ""), (false, 1, false), "nothing can start it");
    }

    #[test]
    fn a_launcher_that_starts_the_real_game_is_waited_for() {
        let launcher = r"C:\Ubi\upc.exe";
        let gap = vec![at(&[launcher]); 30];
        let again = [vec![at(&[launcher, GAME]); 2], gap.clone(), vec![at(&[launcher, GAME])], vec![at(&[])]];
        assert_eq!(played(again.concat(), FOLDER), (true, 1, false));
        // Once the game was really played, its launcher starts nothing more.
        let long = [vec![at(&[launcher, GAME]); 90], gap].concat();
        assert_eq!(played(long, FOLDER), (true, 24, false));
    }

    #[test]
    fn the_pack_ignores_the_windows_of_the_same_clients() {
        let pack: serde_json::Value = serde_json::from_str(include_str!("pack.json")).unwrap();
        let ignored = pack["windows"]["launch"]["fullscreen"]["ignore"].as_array().unwrap();
        let mut known: Vec<&str> = HANDS_OVER.into_iter().chain(CLIENTS).collect();
        known.sort_unstable();
        let mut ignored: Vec<&str> = ignored.iter().map(|name| name.as_str().unwrap()).collect();
        ignored.sort_unstable();
        assert_eq!(ignored, known);
    }

    #[test]
    fn a_path_is_compared_as_windows_does() {
        assert_eq!(plain(r"\\?\C:\Games/Portal 2\"), FOLDER);
    }
}
