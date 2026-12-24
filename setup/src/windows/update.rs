//! An update on Windows: ending GameCore and starting it again, the notice on the TV, the job of the next start,
//! and handing over to a program that outlives the server. No PowerShell anywhere in it.

use std::{
    fs,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Once,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use anyhow::{Context, Result, bail};
use platform::Os;

use super::{
    addon_tasks, running, state_dir,
    steps::{
        boot_screens::BootScreens,
        caddy,
        curtain::Curtain,
        installed_app::InstalledApp,
        kiosk_shell,
        session_task::{self, SessionTask},
        sign_in::WINLOGON,
        user_profile::UserProfile,
        wifi_location::WifiLocation,
    },
    task_xml::{Account, TaskXml, Trigger},
    win32::{
        blank_window::{self, Look, Place},
        registry, services, tasks,
    },
};
use crate::{
    command::command,
    record::Record,
    settings::{Mode, Settings},
    system::{Said, Step, SystemSetup},
    update::guard,
};

pub const GUARD_TASK: &str = r"\GameCore\FinishUpdate";
/// Winlogon starts a shell that dies again at once: it would run from the folder about to be replaced.
const RESTARTS_SHELL: &str = "AutoRestartShell";

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;

const NOTICE: Look = Look {
    class: "GameCoreUpdate",
    place: Place::Over,
    text: Some("Updating GameCore\n\nKeep the PC on. The library comes back by itself."),
    tick: Duration::from_secs(1),
};

pub fn stop_all(root: &Path) -> Result<()> {
    if registry::read(WINLOGON, RESTARTS_SHELL)?.and_then(|value| value.number()).unwrap_or(1) != 0 {
        registry::write(WINLOGON, RESTARTS_SHELL, &0.into())?;
    }
    // As a service: ended with the others, Windows starts it again in the middle of the swap.
    caddy::stop_for_an_update()?;
    addon_tasks::stop()?;
    running::end_all(root)
}

/// Also after a power cut in an update, and at the uninstall, which stops GameCore for good: Windows has no other
/// value, and with 0 a desktop that crashed does not come back.
pub fn let_winlogon_restart_the_shell() -> Result<()> {
    registry::write(WINLOGON, RESTARTS_SHELL, &1.into())
}

pub fn start_all() -> Result<()> {
    let_winlogon_restart_the_shell()?;
    if services::exists(caddy::SERVICE)?
        && let Err(error) = services::start(caddy::SERVICE)
    {
        log::warn!("{error:#}");
    }
    // Ended with the rest, and Winlogon starts it at a sign-in only. Before the session, whose interface takes
    // the player's rights from it.
    if kiosk_shell::text_of(kiosk_shell::OURS, kiosk_shell::KIOSK_SHELL)?.is_some() {
        tasks::run(session_task::SHELL)?;
    }
    addon_tasks::start_those_of_a_console()?;
    if !tasks::run(session_task::SESSION)? {
        bail!("there is no task {}: run the installer again", session_task::SESSION);
    }
    Ok(())
}

/// Black over the whole TV, for a minute or two, would read as a dead console.
pub fn notice(is_on: bool) {
    static IS_ON: AtomicBool = AtomicBool::new(false);
    static MADE: Once = Once::new();
    IS_ON.store(is_on, Ordering::SeqCst);
    if !is_on {
        // It goes at its next tick. The caller is about to end, and the window with it.
        return;
    }
    MADE.call_once(|| {
        thread::spawn(|| {
            let mut is_shown = false;
            let shown = blank_window::run(&NOTICE, move |window| {
                if IS_ON.load(Ordering::SeqCst) {
                    window.cover();
                    if !is_shown {
                        window.paint();
                    }
                    is_shown = true;
                } else if is_shown {
                    window.hide();
                    is_shown = false;
                }
            });
            if let Err(error) = shown {
                log::warn!("no notice of the update: {error:#}");
            }
        });
    });
}

/// The steps for what lives outside the program folder. What the owner declined has no record, and stays so.
fn to_refresh(record: &Record, settings: &Settings, root: &Path) -> Vec<Box<dyn Step>> {
    let mut steps: Vec<Box<dyn Step>> = vec![
        Box::new(InstalledApp { version_of: Some(root.to_owned()) }),
        Box::new(caddy::WebAccess),
        Box::new(SessionTask),
    ];
    if settings.mode == Mode::Console {
        steps.push(Box::new(WifiLocation));
        for step in [Box::new(BootScreens) as Box<dyn Step>, Box::new(UserProfile)] {
            if record.step(step.name()).is_some() {
                steps.push(step);
            }
        }
        // The one of the Python edition was ours too.
        if Curtain.is_recorded(record) {
            steps.push(Box::new(Curtain));
        }
        if record.step("set-kiosk-shell").is_some() {
            steps.push(Box::new(kiosk_shell::KioskShell));
        }
    }
    steps
}

/// By the program of the version in `root`, or by the one before on the way back. GameCore is stopped.
pub fn refresh(system: &dyn SystemSetup, root: &Path) -> Result<()> {
    let mut record = Record::open(&state_dir())?;
    let mut settings = Settings::installed(&record, &system.facts())?.context("GameCore is not installed")?;
    settings.root = root.to_owned();
    let say = |said| {
        if let Said::Line(text) | Said::Warning(text) = said {
            println!("{text}");
        }
    };
    let mut failed = Vec::new();
    for step in to_refresh(&record, &settings, root) {
        let changes = step.plan(&settings, &record);
        if changes.as_ref().is_ok_and(Vec::is_empty) {
            continue;
        }
        if let Err(error) = changes.and_then(|_| step.apply(&settings, &mut record, &say)) {
            say(Said::Warning(format!("{}: {error:#}", step.label())));
            // The others are extras: the new version runs without them.
            if step.is_core() {
                failed.push(step.label());
            }
        }
    }
    if failed.is_empty() { Ok(()) } else { bail!("{} could not be brought up to date", failed.join(", ")) }
}

/// From here on, a start of the PC first puts right what a power cut left: nobody can type at a console.
pub fn set_guard(is_on: bool) -> Result<()> {
    if !is_on {
        // The end of every repair: a PC that was unplugged in an update starts GameCore by itself, not by us.
        let_winlogon_restart_the_shell()?;
        return tasks::delete(GUARD_TASK);
    }
    let state = state_dir();
    let program = guard::program(&state, Os::Windows);
    let task = TaskXml {
        description: "GameCore: undo an update that the PC was switched off in",
        account: Account::System,
        trigger: Some(Trigger::StartUp { delay: "" }),
        program: &program,
        arguments: "guard",
        folder: &state,
    };
    tasks::register(GUARD_TASK, &task.text())?;
    // Windows keeps what is written in memory for up to a minute: a PC that was unplugged had no trace of the
    // task, which lives in the registry.
    registry::flush(r"HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Schedule\TaskCache")?;
    registry::flush(r"HKLM:\SYSTEM\CurrentControlSet\Services")
}

/// `gamecore-setup apply`, from a copy in the folder where administrators alone write, out of the server's reach:
/// the server is ended in a moment, and all it started.
pub fn hand_over(archive: &Path) -> Result<()> {
    let state = state_dir();
    fs::create_dir_all(crate::update::folder(&state))?;
    guard::keep_program(&state, Os::Windows)?;
    let program = guard::program(&state, Os::Windows);
    let start = |flags: u32| -> Result<std::io::Result<std::process::Child>> {
        let mut command = command(&program)?;
        command.arg("apply").arg(archive).current_dir(&state);
        command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        Ok(command.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP | flags).spawn())
    };
    // The job of a task may refuse to let it go. That one does not end what is in it.
    match start(CREATE_BREAKAWAY_FROM_JOB)? {
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => start(0)?,
        started => started,
    }
    .with_context(|| program.display().to_string())?;
    Ok(())
}

/// Only administrators write there: the archive is checked again before it is used, but it is large.
pub fn download_dir() -> PathBuf {
    let folder = state_dir().join("download");
    if let Err(error) = fs::create_dir_all(&folder) {
        log::warn!("{}: {error}", folder.display());
    }
    folder
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows::tests::{record_of, settings};

    fn names(record: &str, settings: &Settings) -> Vec<&'static str> {
        let folder = tempfile::tempdir().unwrap();
        let record = record_of(folder.path(), record);
        to_refresh(&record, settings, &settings.root).iter().map(|step| step.name()).collect()
    }

    #[test]
    fn what_the_owner_declined_is_not_brought_by_an_update() {
        let plain =
            names(r#"{"settings":{},"set-kiosk-shell":{"MachineShell":"explorer.exe"}}"#, &settings());
        assert!(!plain.contains(&"configure-boot-visuals") && !plain.contains(&"set-user-profile"));
        assert!(plain.contains(&"set-kiosk-shell"));
        let quiet = names(r#"{"settings":{},"configure-boot-visuals":{"bootuxdisabled":null}}"#, &settings());
        assert!(quiet.contains(&"configure-boot-visuals") && !quiet.contains(&"set-kiosk-shell"));
    }

    #[test]
    fn an_update_of_an_application_brings_nothing_of_a_console() {
        let mut settings = settings();
        settings.mode = Mode::Application;
        assert_eq!(
            names(r#"{"settings":{}}"#, &settings),
            ["register-installed-app", "install-caddy", "register-session-task"]
        );
    }
}
