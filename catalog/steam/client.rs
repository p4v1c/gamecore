//! Steam for Windows: where it is, and bringing one that already runs into the game GameCore follows. Closing
//! it and starting it again takes nine seconds, this less than one.

use std::{env, io, path::PathBuf, thread, time::Duration};

use platform::{Hive, Installers, Running, SessionTools};

pub const KEY: &str = r"Software\Valve\Steam";
pub const IMAGE: &str = "steam.exe";
/// What a Steam that runs answers with Big Picture. `-gamepadui` handed to it opens nothing.
pub const BIG_PICTURE: &str = "steam://open/bigpicture";
const TO_CLOSE: Duration = Duration::from_secs(90);
/// It updates itself: it leaves, and another one comes a few seconds later.
const TO_COME_BACK: Duration = Duration::from_secs(20);
const LOOK_EVERY: Duration = Duration::from_secs(2);

pub fn find(installers: &dyn Installers) -> Option<PathBuf> {
    let told = installers.value(Hive::User, KEY, "SteamExe").map(PathBuf::from);
    let programs = env::var_os("ProgramFiles(x86)").unwrap_or_else(|| r"C:\Program Files (x86)".into());
    let usual = PathBuf::from(programs).join("Steam").join(IMAGE);
    told.into_iter().chain([usual]).find(|program| program.is_file())
}

/// Counted in looks, never read off a clock: a game that is put aside stops this program too, and the hours it
/// slept are not time spent waiting.
pub fn wait(limit: Duration, mut is_done: impl FnMut() -> bool) -> bool {
    let mut waited = Duration::ZERO;
    while !is_done() {
        if waited >= limit {
            return false;
        }
        thread::sleep(if cfg!(test) { Duration::ZERO } else { LOOK_EVERY });
        waited += LOOK_EVERY;
    }
    true
}

/// The processes of a program and all that they started, parents first. A child is one only if it is younger:
/// Windows gives the number of a dead parent to a stranger.
pub fn family(running: &[Running], name: &str) -> Vec<u32> {
    let mut found: Vec<&Running> = running.iter().filter(|process| process.name == name).collect();
    let mut at = 0;
    while let Some(parent) = found.get(at).copied() {
        let is_child = |process: &&Running| process.parent == parent.pid && process.born >= parent.born;
        for child in running.iter().filter(is_child) {
            if !found.iter().any(|known| known.pid == child.pid) {
                found.push(child);
            }
        }
        at += 1;
    }
    found.into_iter().map(|process| process.pid).collect()
}

pub struct Steam<'a> {
    pub tools: &'a dyn SessionTools,
    /// Starts `steam.exe` with these arguments.
    pub start: &'a dyn Fn(&[&str]) -> io::Result<()>,
}

impl Steam<'_> {
    pub fn is_running(&self) -> bool {
        self.tools.every_process().iter().any(|process| process.name == IMAGE)
    }

    /// Whether every one of them is now a part of the game.
    pub fn take_in(&self) -> bool {
        let running = self.tools.every_process();
        let joined = self.tools.adopt(&family(&running, IMAGE));
        let mut own = running.iter().filter(|process| process.name == IMAGE).peekable();
        own.peek().is_some() && own.all(|process| joined.contains(&process.pid))
    }

    /// Asks it to leave: it sends the saves to the cloud first. `false`: it is still there.
    pub fn close(&self) -> bool {
        if self.is_running()
            && let Err(error) = (self.start)(&["-shutdown"])
        {
            eprintln!("steam: {error}");
        }
        wait(TO_CLOSE, || !self.is_running())
    }

    /// Big Picture, until Steam leaves for good. `false`: the one that runs cannot be used.
    pub fn play(&self, args: &[&str]) -> io::Result<bool> {
        let args = if !self.is_running() {
            args
        } else if self.take_in() {
            &[BIG_PICTURE]
        } else if self.close() {
            args
        } else {
            return Ok(false);
        };
        (self.start)(args)?;
        while wait(TO_COME_BACK, || self.is_running()) {
            while self.is_running() {
                wait(LOOK_EVERY, || false);
            }
        }
        Ok(true)
    }
}

#[cfg(test)]
pub mod tests {
    use std::{cell::RefCell, path::Path, sync::Mutex};

    use platform::{PadMirror, Result};

    use super::*;

    /// A PC where each look at the processes answers the next of a list; the last one stays.
    #[derive(Default)]
    pub struct Scene {
        pub looks: Mutex<Vec<Vec<Running>>>,
        pub refuses: bool,
        pub done: Mutex<Vec<String>>,
    }

    impl Scene {
        pub fn new(looks: Vec<Vec<Running>>) -> Self {
            Self { looks: Mutex::new(looks), ..Self::default() }
        }

        fn look(&self) -> Vec<Running> {
            let mut looks = self.looks.lock().unwrap();
            if looks.len() > 1 { looks.remove(0) } else { looks.first().cloned().unwrap_or_default() }
        }
    }

    impl SessionTools for Scene {
        fn every_process(&self) -> Vec<Running> {
            self.look()
        }

        fn own_processes(&self) -> Vec<Running> {
            self.look()
        }

        fn adopt(&self, pids: &[u32]) -> Vec<u32> {
            self.done.lock().unwrap().push(format!("adopt {pids:?}"));
            if self.refuses { Vec::new() } else { pids.to_vec() }
        }

        fn end(&self, pid: u32) {
            self.done.lock().unwrap().push(format!("end {pid}"));
        }

        fn open(&self, target: &Path) -> Result<()> {
            self.done.lock().unwrap().push(format!("open {}", target.display()));
            Ok(())
        }

        fn mirror_pads(&self) -> Result<Option<PadMirror>> {
            Ok(None)
        }
    }

    pub fn process(pid: u32, parent: u32, born: u64, path: &str) -> Running {
        let name = path.rsplit('\\').next().unwrap_or_default().to_lowercase();
        Running { pid, parent, born, name, path: path.into(), args: Vec::new() }
    }

    #[test]
    fn a_family_leaves_out_a_stranger_with_an_old_number() {
        let running = [
            process(1, 0, 1, "explorer.exe"),
            process(5, 1, 10, "steam.exe"),
            process(6, 5, 11, "steamwebhelper.exe"),
            process(7, 6, 12, "game.exe"),
            process(8, 5, 3, "old.exe"),
        ];
        assert_eq!(family(&running, IMAGE), [5, 6, 7]);
        assert!(family(&running, "none.exe").is_empty());
    }

    fn play(scene: &Scene) -> (bool, Vec<String>) {
        let started = RefCell::new(Vec::new());
        let start = |args: &[&str]| {
            started.borrow_mut().push(args.join(" "));
            Ok(())
        };
        let is_done = Steam { tools: scene, start: &start }.play(&["-gamepadui"]).unwrap();
        (is_done, started.into_inner())
    }

    #[test]
    fn a_steam_that_runs_is_taken_in_and_the_others_start_fresh() {
        let steam = || vec![process(5, 1, 10, "steam.exe")];
        let (is_done, started) = play(&Scene::new(vec![steam(), steam(), steam(), vec![]]));
        assert_eq!((is_done, started), (true, vec![BIG_PICTURE.to_owned()]));

        let (is_done, started) = play(&Scene::new(vec![vec![], steam(), vec![]]));
        assert_eq!((is_done, started), (true, vec!["-gamepadui".to_owned()]));

        let refusing = Scene { refuses: true, ..Scene::new(vec![steam(), steam(), steam(), vec![]]) };
        assert_eq!(play(&refusing), (true, vec!["-shutdown".to_owned(), "-gamepadui".to_owned()]));

        let stuck = Scene { refuses: true, ..Scene::new(vec![steam()]) };
        assert_eq!(play(&stuck), (false, vec!["-shutdown".to_owned()]));
    }

    #[test]
    fn a_steam_that_updates_itself_is_waited_for() {
        let steam = || vec![process(5, 1, 10, "steam.exe")];
        let scene = Scene::new(vec![vec![], steam(), vec![], vec![], steam(), steam(), vec![]]);
        assert!(play(&scene).0);
        assert_eq!(scene.looks.lock().unwrap().len(), 1, "it left while Steam was coming back");
    }
}
