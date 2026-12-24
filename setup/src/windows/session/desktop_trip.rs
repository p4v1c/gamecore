//! From GameCore to the desktop of Windows and back, on a console where GameCore is the shell. Spec 11 §1.13.
//!
//! Explorer is the desktop, with its taskbar, only when the machine's `Shell` value names it at the moment it
//! starts. Only this side has the rights to write that value: it points it at Explorer for the start, and back.

use std::{path::PathBuf, process::Command, time::Duration};

use anyhow::{Context, Result};

use super::shell::DESKTOP_EVENT;
use crate::{
    server::wait,
    windows::{
        steps::{
            kiosk_shell::{EXPLORER, KIOSK_SHELL, OURS, SHELL, text_of},
            sign_in::WINLOGON,
        },
        win32::{processes, registry, screen, shell::system_folder, signals},
    },
};

/// The first start after a sign-in builds the start menu.
pub const EXPLORER_LIMIT: Duration = Duration::from_secs(45);
const LEAVING: Duration = Duration::from_secs(8);

pub trait Desktop {
    /// The command of our shell, on a console that has it.
    fn kiosk_shell(&self) -> Result<Option<String>>;
    fn shell(&self) -> Result<Option<String>>;
    fn set_shell(&self, command: &str) -> Result<()>;
    fn has_taskbar(&self) -> bool;
    fn is_ending(&self) -> bool;
    /// Our shell starts Explorer with the player's rights. `false`: it does not run.
    fn ask_our_shell(&self) -> bool;
    fn start(&self, program: &str) -> Result<()>;
    fn ask_explorer_to_leave(&self);
    /// Its windows of folders too.
    fn end_explorer(&self);
}

pub struct Real;

/// Where Windows itself starts the desktop. What runs at a sign-in keeps this folder as its own, and Windows
/// refuses to move or remove it meanwhile: it must not be GameCore's.
pub fn start_program(name: &str) -> Result<()> {
    let folder = system_folder();
    // Explorer is one folder above the others.
    let beside = folder.join(name);
    let program: PathBuf = if beside.is_file() { beside } else { folder.with_file_name(name) };
    Command::new(&program).current_dir(&folder).spawn().with_context(|| program.display().to_string())?;
    Ok(())
}

impl Desktop for Real {
    fn kiosk_shell(&self) -> Result<Option<String>> {
        Ok(text_of(OURS, KIOSK_SHELL)?.filter(|command| !command.is_empty()))
    }

    fn shell(&self) -> Result<Option<String>> {
        text_of(WINLOGON, SHELL)
    }

    fn set_shell(&self, command: &str) -> Result<()> {
        registry::write(WINLOGON, SHELL, &command.into())
    }

    fn has_taskbar(&self) -> bool {
        screen::has_taskbar()
    }

    fn is_ending(&self) -> bool {
        screen::is_ending()
    }

    fn ask_our_shell(&self) -> bool {
        signals::send(DESKTOP_EVENT)
    }

    fn start(&self, program: &str) -> Result<()> {
        start_program(program)
    }

    fn ask_explorer_to_leave(&self) {
        screen::ask_explorer_to_leave();
    }

    fn end_explorer(&self) {
        let here = processes::own_session();
        for process in processes::all().unwrap_or_default() {
            let is_explorer =
                process.program.file_name().is_some_and(|name| name.eq_ignore_ascii_case(EXPLORER));
            if is_explorer && process.session == here {
                processes::end(process.pid);
            }
        }
    }
}

/// Makes GameCore the shell again. Never where the owner declined it.
pub fn rearm(desktop: &dyn Desktop) -> Result<()> {
    let Some(ours) = desktop.kiosk_shell()? else { return Ok(()) };
    let present = desktop.shell()?;
    if present.as_ref() != Some(&ours) {
        log::warn!("the shell was {present:?}; it is GameCore again");
        desktop.set_shell(&ours)?;
    }
    Ok(())
}

/// A console that becomes an application, or that GameCore leaves, has no shell any more, and Windows starts
/// Explorer at the next sign-in only: the screen stayed black, and the interface of an application takes the
/// player's rights from the desktop.
pub fn open_the_desktop(desktop: &dyn Desktop) -> Result<()> {
    let is_explorers = desktop.shell()?.is_some_and(|shell| shell.eq_ignore_ascii_case(EXPLORER));
    if is_explorers && !desktop.has_taskbar() && !desktop.is_ending() {
        desktop.start(EXPLORER)?;
        wait(EXPLORER_LIMIT, || desktop.has_taskbar());
    }
    Ok(())
}

pub struct Trip<'a> {
    desktop: &'a dyn Desktop,
    opening: Duration,
    leaving: Duration,
}

impl Trip<'_> {
    pub fn real() -> Self {
        Self { desktop: &Real, opening: EXPLORER_LIMIT, leaving: LEAVING }
    }

    /// Whether the desktop is there.
    pub fn open(&self) -> Result<bool> {
        self.open_with(|| self.desktop.ask_our_shell())
    }

    /// Without our shell, which may be what does not work.
    pub fn open_alone(&self) -> Result<bool> {
        self.open_with(|| false)
    }

    fn open_with(&self, ask_our_shell: impl Fn() -> bool) -> Result<bool> {
        if self.desktop.has_taskbar() {
            return Ok(true);
        }
        // The interface ends well at a sign-out too: nobody asked for the desktop.
        if self.desktop.is_ending() {
            log::info!("Windows signs out: no desktop to open");
            return Ok(false);
        }
        let ours = self.desktop.kiosk_shell()?;
        let start = || -> Result<bool> {
            if ours.is_some() {
                self.desktop.set_shell(EXPLORER)?;
            }
            if !ask_our_shell() {
                self.desktop.start(EXPLORER)?;
            }
            Ok(wait(self.opening, || self.desktop.has_taskbar()))
        };
        let is_open = start();
        // Whatever happened: the next start of the PC is GameCore's.
        if let Some(ours) = &ours {
            self.desktop.set_shell(ours)?;
        }
        match is_open {
            Ok(true) => {
                log::info!("the desktop is open");
                return Ok(true);
            }
            Ok(false) => log::error!("Explorer showed no taskbar: Task Manager opens"),
            Err(error) => log::error!("Explorer does not start: {error:#}. Task Manager opens"),
        }
        // Never nothing: it can start any program (File, Run new task).
        self.desktop.start("taskmgr.exe")?;
        Ok(false)
    }

    /// Whether Explorer left by itself.
    pub fn close(&self) -> Result<bool> {
        if self.desktop.kiosk_shell()?.is_none() {
            // Explorer is the shell of this PC, and stays.
            return Ok(true);
        }
        self.desktop.ask_explorer_to_leave();
        let has_left = wait(self.leaving, || !self.desktop.has_taskbar());
        self.desktop.end_explorer();
        log::info!("the desktop is closed{}", if has_left { "" } else { ", by force" });
        Ok(has_left)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use anyhow::bail;

    use super::*;

    const SHELL_OF_OURS: &str = r#""C:\G\bin\gamecore-session.exe" shell"#;

    /// A Windows that is not there.
    struct Fake {
        kiosk: bool,
        shell: RefCell<String>,
        /// What `Shell` named when Explorer started.
        seen: RefCell<Vec<String>>,
        started: RefCell<Vec<String>>,
        taskbar: Cell<bool>,
        ending: bool,
        has_our_shell: bool,
        explorer_works: bool,
    }

    impl Fake {
        fn new() -> Self {
            Self {
                kiosk: true,
                shell: RefCell::new(SHELL_OF_OURS.to_owned()),
                seen: RefCell::default(),
                started: RefCell::default(),
                taskbar: Cell::new(false),
                ending: false,
                has_our_shell: true,
                explorer_works: true,
            }
        }

        fn trip(&self) -> Trip<'_> {
            Trip { desktop: self, opening: Duration::ZERO, leaving: Duration::ZERO }
        }

        fn explorer_starts(&self) {
            self.seen.borrow_mut().push(self.shell.borrow().clone());
            self.taskbar.set(self.explorer_works);
        }
    }

    impl Desktop for Fake {
        fn kiosk_shell(&self) -> Result<Option<String>> {
            Ok(self.kiosk.then(|| SHELL_OF_OURS.to_owned()))
        }

        fn shell(&self) -> Result<Option<String>> {
            Ok(Some(self.shell.borrow().clone()))
        }

        fn set_shell(&self, command: &str) -> Result<()> {
            command.clone_into(&mut self.shell.borrow_mut());
            Ok(())
        }

        fn has_taskbar(&self) -> bool {
            self.taskbar.get()
        }

        fn is_ending(&self) -> bool {
            self.ending
        }

        fn ask_our_shell(&self) -> bool {
            if self.has_our_shell {
                self.explorer_starts();
            }
            self.has_our_shell
        }

        fn start(&self, program: &str) -> Result<()> {
            self.started.borrow_mut().push(program.to_owned());
            if program == EXPLORER {
                if !self.explorer_works {
                    bail!("it does not start");
                }
                self.explorer_starts();
            }
            Ok(())
        }

        fn ask_explorer_to_leave(&self) {
            self.taskbar.set(false);
        }

        fn end_explorer(&self) {
            self.started.borrow_mut().push("end explorer".to_owned());
        }
    }

    // spec 11 R57
    #[test]
    fn the_shell_is_put_back_at_each_start_and_never_where_it_was_declined() {
        let console = Fake::new();
        console.set_shell(EXPLORER).unwrap();
        rearm(&console).unwrap();
        assert_eq!(*console.shell.borrow(), SHELL_OF_OURS);
        let desktop = Fake { kiosk: false, shell: RefCell::new(EXPLORER.to_owned()), ..Fake::new() };
        rearm(&desktop).unwrap();
        assert_eq!(*desktop.shell.borrow(), EXPLORER);
    }

    #[test]
    fn explorer_is_the_shell_while_it_starts_and_no_longer() {
        for has_our_shell in [true, false] {
            let pc = Fake { has_our_shell, ..Fake::new() };
            assert!(pc.trip().open().unwrap());
            assert_eq!(*pc.seen.borrow(), [EXPLORER]);
            assert_eq!(*pc.shell.borrow(), SHELL_OF_OURS);
            assert_eq!(pc.started.borrow().is_empty(), has_our_shell);
        }
    }

    // spec 11 R58
    #[test]
    fn without_a_taskbar_the_shell_comes_back_and_task_manager_opens() {
        for has_our_shell in [true, false] {
            let pc = Fake { explorer_works: false, has_our_shell, ..Fake::new() };
            assert!(!pc.trip().open().unwrap());
            assert_eq!(*pc.shell.borrow(), SHELL_OF_OURS);
            assert_eq!(pc.started.borrow().last().unwrap(), "taskmgr.exe");
        }
    }

    // spec 11 R59
    #[test]
    fn a_sign_out_is_no_trip_to_the_desktop() {
        let pc = Fake { ending: true, ..Fake::new() };
        assert!(!pc.trip().open().unwrap());
        assert!(pc.started.borrow().is_empty() && pc.seen.borrow().is_empty());
    }

    #[test]
    fn explorer_leaves_only_where_it_is_not_the_shell() {
        let console = Fake::new();
        console.taskbar.set(true);
        assert!(console.trip().close().unwrap());
        assert_eq!(*console.started.borrow(), ["end explorer"]);
        let desktop = Fake { kiosk: false, ..Fake::new() };
        desktop.taskbar.set(true);
        assert!(desktop.trip().close().unwrap());
        assert!(desktop.taskbar.get() && desktop.started.borrow().is_empty());
    }

    #[test]
    fn a_console_that_became_an_application_gets_its_desktop_at_once() {
        let pc = |shell: &str, taskbar| {
            let pc = Fake::new();
            pc.set_shell(shell).unwrap();
            pc.taskbar.set(taskbar);
            open_the_desktop(&pc).unwrap();
            pc.started.take()
        };
        assert_eq!(pc(EXPLORER, false), [EXPLORER]);
        assert!(pc(EXPLORER, true).is_empty());
        assert!(pc(r"C:\Other\shell.exe", false).is_empty(), "the shell of somebody else");
    }
}
