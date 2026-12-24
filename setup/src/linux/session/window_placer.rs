//! What places the windows of a console: KWin, or openbox where the system has no KWin for X11. It gets its
//! own settings without one key: Alt+Tab or Meta would take the player out of GameCore, with a pad only.

use std::{
    fs::{self, DirBuilder},
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use anyhow::{Context, Result};

use super::{runtime::log, select::WINDOW_MANAGERS};
use crate::command::command;

/// More failures than this in a minute: the session goes on without one.
const PATIENCE: usize = 3;
const MINUTE: Duration = Duration::from_secs(60);

const ACTIONS: [&str; 25] = [
    "Walk Through Windows",
    "Walk Through Windows (Reverse)",
    "Walk Through Windows Alternative",
    "Walk Through Windows Alternative (Reverse)",
    "Walk Through Windows of Current Application",
    "Walk Through Windows of Current Application (Reverse)",
    "Window Close",
    "Window Operations Menu",
    "Window Minimize",
    "Window Maximize",
    "Window Fullscreen",
    "Window Quick Tile Left",
    "Window Quick Tile Right",
    "Kill Window",
    "Suspend Compositing",
    "Show Desktop",
    "Expose",
    "ExposeAll",
    "ExposeClass",
    "Switch to Next Desktop",
    "Switch to Previous Desktop",
    "Switch One Desktop Down",
    "Switch One Desktop Up",
    "Switch One Desktop to the Left",
    "Switch One Desktop to the Right",
];

/// The last block: the interface draws every change itself, and KWin's effects would zoom it on top.
const KWIN: &str = "[ModifierOnlyShortcuts]
Meta=

[Windows]
RollOverDesktops=false

[Plugins]
fadeEnabled=false
glideEnabled=false
scaleEnabled=false
fullscreenEnabled=false
";

const OPENBOX: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<openbox_config xmlns="http://openbox.org/3.4/rc">
  <keyboard></keyboard>
  <mouse></mouse>
</openbox_config>
"#;

/// What the loop of the session does next.
#[derive(Debug, PartialEq, Eq)]
pub enum Look {
    Runs,
    /// It was closed: the session ends with it.
    Closed,
    /// There is none, or it does not stay. The interface fills the screen without it.
    None,
}

pub struct WindowPlacer {
    program: Option<PathBuf>,
    settings: PathBuf,
    child: Option<Child>,
    picom: Option<Child>,
    failures: Vec<Instant>,
}

impl WindowPlacer {
    /// `settings`: a folder of the session. The player's own settings are never written: the same account may
    /// open a desktop too. Spec 11 R55.
    pub fn new(settings: PathBuf) -> Result<Self> {
        write_settings(&settings)?;
        let program = WINDOW_MANAGERS
            .iter()
            .map(|name| Path::new("/usr/bin").join(name))
            .find(|program| program.exists());
        if program.is_none() {
            log("no window manager here: a game may open behind GameCore. sudo pacman -S kwin-x11");
        }
        Ok(Self { program, settings, child: None, picom: None, failures: vec![] })
    }

    fn command(&self, program: &Path) -> Result<Command> {
        let mut command = command(program)?;
        command.env("XDG_CURRENT_DESKTOP", "GameCore").env("XDG_SESSION_DESKTOP", "gamecore");
        // For this one program: the interface and the emulators read their own settings there.
        command.env("XDG_CONFIG_HOME", &self.settings).stdin(Stdio::null());
        if program.ends_with("openbox") {
            command.arg("--config-file").arg(self.settings.join("openbox/rc.xml"));
        }
        Ok(command)
    }

    fn start(&mut self, program: &Path) -> Result<()> {
        // It draws no transparency: without picom a bezel is a black sheet over the game.
        if program.ends_with("openbox") && !is_running(&mut self.picom) {
            // Drawing only what changed, it left black holes in the pages, there until something moved over them:
            // 21 pictures of 60 with a message coming and going, none this way.
            let words = ["--config", "/dev/null", "--backend", "xrender", "--vsync", "--no-use-damage"];
            let mut picom = command(Path::new("/usr/bin/picom"))?;
            match picom.args(words).stdin(Stdio::null()).spawn() {
                Ok(child) => self.picom = Some(child),
                Err(error) => log(&format!("no picom, and a bezel hides its game: {error}")),
            }
        }
        self.child = Some(self.command(program)?.spawn().with_context(|| program.display().to_string())?);
        log(&format!("{} places the windows", program.display()));
        Ok(())
    }

    /// Starts it, or again when it fell. Asked several times a minute.
    pub fn look(&mut self) -> Result<Look> {
        let Some(program) = self.program.clone() else { return Ok(Look::None) };
        if let Some(child) = &mut self.child {
            let Some(status) = child.try_wait()? else { return Ok(Look::Runs) };
            self.child = None;
            if status.success() {
                return Ok(Look::Closed);
            }
            log(&format!("{} fell ({status})", program.display()));
            self.failures.retain(|at| at.elapsed() < MINUTE);
            self.failures.push(Instant::now());
            if self.failures.len() > PATIENCE {
                log("it does not stay: GameCore goes on without it, and without bezels");
                self.program = None;
                return Ok(Look::None);
            }
        }
        self.start(&program)?;
        Ok(Look::Runs)
    }
}

fn is_running(child: &mut Option<Child>) -> bool {
    child.as_mut().is_some_and(|child| matches!(child.try_wait(), Ok(None)))
}

/// It holds the screen: left behind, the next session would find its windows.
impl Drop for WindowPlacer {
    fn drop(&mut self) {
        for child in [&mut self.child, &mut self.picom].into_iter().flatten() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn write_settings(folder: &Path) -> Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(folder.join("openbox"))?;
    // "No key", which is not the same as leaving the line out.
    let mut keys = "[kwin]\n".to_owned();
    for action in ACTIONS {
        keys.push_str(&format!("{action}=none,none,\n"));
    }
    for (name, text) in [("kglobalshortcutsrc", keys.as_str()), ("kwinrc", KWIN), ("openbox/rc.xml", OPENBOX)]
    {
        fs::write(folder.join(name), text).with_context(|| name.to_owned())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{os::unix::fs::PermissionsExt, thread};

    use super::*;

    fn manager(folder: &Path, script: &str) -> WindowPlacer {
        let program = folder.join("wm");
        fs::write(&program, format!("#!/bin/sh\necho x >> '{}/starts'\n{script}\n", folder.display()))
            .unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let settings = folder.join("settings");
        write_settings(&settings).unwrap();
        WindowPlacer { program: Some(program), settings, child: None, picom: None, failures: vec![] }
    }

    /// Until it says something else than that it runs.
    fn end(manager: &mut WindowPlacer) -> Look {
        for _ in 0..1000 {
            match manager.look().unwrap() {
                Look::Runs => thread::sleep(Duration::from_millis(5)),
                look => return look,
            }
        }
        Look::Runs
    }

    #[test]
    fn one_that_falls_again_and_again_does_not_take_the_session_with_it() {
        let folder = tempfile::tempdir().unwrap();
        let mut manager = manager(folder.path(), "exit 3");
        assert_eq!(end(&mut manager), Look::None);
        assert_eq!(fs::read_to_string(folder.path().join("starts")).unwrap().lines().count(), 4);
        assert_eq!(manager.look().unwrap(), Look::None);
    }

    #[test]
    fn one_that_was_closed_ends_the_session() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(end(&mut manager(folder.path(), "exit 0")), Look::Closed);
    }

    // spec 11 R55
    #[test]
    fn no_key_leaves_gamecore_and_the_players_settings_are_not_touched() {
        let folder = tempfile::tempdir().unwrap();
        let manager = manager(folder.path(), "exit 0");
        let keys = fs::read_to_string(manager.settings.join("kglobalshortcutsrc")).unwrap();
        for action in ["Walk Through Windows", "Window Close", "Show Desktop"] {
            assert!(keys.contains(&format!("\n{action}=none,none,\n")), "{action}");
        }
        assert!(fs::read_to_string(manager.settings.join("kwinrc")).unwrap().contains("\nMeta=\n"));
        let kwin = manager.command(Path::new("/usr/bin/kwin_x11")).unwrap();
        assert!(kwin.get_envs().any(|(name, value)| {
            name == "XDG_CONFIG_HOME" && value == Some(manager.settings.as_os_str())
        }));
        let openbox = manager.command(Path::new("/usr/bin/openbox")).unwrap();
        assert!(openbox.get_args().any(|word| word == manager.settings.join("openbox/rc.xml")));
    }
}
