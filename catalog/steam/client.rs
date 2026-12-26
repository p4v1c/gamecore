//! Steam for Windows: where it is, and bringing one that already runs into the game GameCore follows. Closing
//! it and starting it again takes nine seconds, this less than one.

use std::{env, io, path::PathBuf, time::Duration};

use platform::{Hive, Installers, SessionTools};

use crate::packs::processes::{LOOK_EVERY, family, wait};

pub const KEY: &str = r"Software\Valve\Steam";
pub const IMAGE: &str = "steam.exe";
/// What a Steam that runs answers with Big Picture. `-gamepadui` handed to it opens nothing.
pub const BIG_PICTURE: &str = "steam://open/bigpicture";
const TO_CLOSE: Duration = Duration::from_secs(90);
/// It updates itself: it leaves, and another one comes a few seconds later.
const TO_COME_BACK: Duration = Duration::from_secs(20);

pub fn find(installers: &dyn Installers) -> Option<PathBuf> {
    let told = installers.value(Hive::User, KEY, "SteamExe").map(PathBuf::from);
    let programs = env::var_os("ProgramFiles(x86)").unwrap_or_else(|| r"C:\Program Files (x86)".into());
    let usual = PathBuf::from(programs).join("Steam").join(IMAGE);
    told.into_iter().chain([usual]).find(|program| program.is_file())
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

    use platform::{PadMirror, Result, Running};

    use super::*;
    use crate::packs::processes::tests::process;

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
