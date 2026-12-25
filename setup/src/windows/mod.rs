//! Installing on Windows, and what runs GameCore there. `docs/architecture/setup-windows.md`.
//!
//! Raw calls of Windows are in `win32/` and nowhere else.

mod access;
mod addon_tasks;
mod curtain;
mod fetch;
mod folders;
mod python;
mod running;
mod session;
mod steps;
mod system_version;
mod task_xml;
mod unpack;
mod update;
mod win32;
mod windows_account;

use std::{
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    time::Duration,
};

use anyhow::{Context, Result, anyhow};
use platform::{Cancel, EnvChange, Launch, Os, Present, SESSION_VARIABLE, roots::Roots};

pub use self::unpack::run_from_the_installer;
use self::win32::{accounts, shell, signals, token};
use crate::{
    record::Record,
    secret::Secret,
    settings::{Facts, Mode, Settings, data_root_of_a_new_install},
    steps::Common,
    system::{Step, SystemSetup},
};

pub struct Windows;

/// The first start of a program Windows has never seen is read by its antivirus: 17 s in a VM.
const WINDOW_LIMIT: Duration = Duration::from_secs(120);
/// Beside the program folder, until Windows starts again.
const REMOVED: &str = "GameCore-removed.exe";

/// The program `gamecore-session`.
pub fn session(arguments: &[String]) -> ExitCode {
    session::run(arguments)
}

fn state_dir() -> PathBuf {
    Roots::find().state
}

impl SystemSetup for Windows {
    fn facts(&self) -> Facts {
        let player = windows_account::player();
        let profile = player.as_deref().and_then(|player| windows_account::Profile::of(player).ok());
        let documents = profile.as_ref().and_then(windows_account::Profile::documents);
        let text = |path: &Path| path.to_string_lossy().into_owned();
        let programs =
            std::env::var_os("ProgramFiles").map_or_else(|| r"C:\Program Files".into(), PathBuf::from);
        let folder = profile.map_or_else(|| PathBuf::from(r"C:\"), |profile| profile.folder);
        Facts {
            os: Os::Windows,
            player,
            root: programs.join("GameCore"),
            data: data_root_of_a_new_install(&text(documents.as_ref().unwrap_or(&folder)), &text(&folder))
                .into(),
        }
    }

    fn check_system(&self) -> Result<()> {
        system_version::check(system_version::build()?)
    }

    fn state_dir(&self) -> PathBuf {
        state_dir()
    }

    fn prepare_state_dir(&self) -> Result<()> {
        folders::prepare_state(&state_dir())
    }

    fn protect(&self, folder: &Path) -> Result<()> {
        folders::protect(folder, false)
    }

    fn steps(&self, common: Common) -> Vec<Box<dyn Step>> {
        steps::all(common)
    }

    fn is_open(&self) -> bool {
        // Seen from the sign-in of the player only, which is where an update runs.
        signals::is_held(session::SESSION_MUTEX)
    }

    fn stop_all(&self, root: &Path) -> Result<()> {
        update::stop_all(root)
    }

    fn start_all(&self, _root: &Path) -> Result<()> {
        update::start_all()
    }

    fn update_notice(&self, is_on: bool) {
        update::notice(is_on);
    }

    fn interface_is_shown(&self) -> Option<bool> {
        let record = Record::open(&state_dir()).ok()?;
        running::shows(Path::new(record.setting("CodeRoot")?))
    }

    fn refresh(&self, root: &Path) -> Result<()> {
        update::refresh(self, root)
    }

    fn guard(&self, is_on: bool) -> Result<()> {
        update::set_guard(is_on)
    }

    fn hand_over(&self, archive: &Path) -> Result<()> {
        update::hand_over(archive)
    }

    fn download_dir(&self) -> PathBuf {
        update::download_dir()
    }

    /// The server and its games have the rights of the installer here, and the player's folder is the player's
    /// by the rights it gives to what comes in it.
    fn as_player(&self, _settings: &Settings, command: Command) -> Command {
        command
    }

    fn account(&self, player: &str) -> String {
        windows_account::qualified(player)
    }

    fn check_account(&self, settings: &Settings) -> Result<()> {
        accounts::sid_of(&windows_account::qualified(&settings.player)).map(drop)
    }

    fn give_to_player(&self, settings: &Settings, folder: &Path) -> Result<()> {
        folders::give(folder, &windows_account::qualified(&settings.player))
    }

    fn addon_python(&self, data: &Path, refresh: bool) -> Result<Option<PathBuf>> {
        python::for_addons(data, refresh).map(Some)
    }

    fn addon_was_installed(&self, _data: &Path) -> Result<()> {
        let mode = Settings::installed(&Record::open(&state_dir())?, &self.facts())?.map(|it| it.mode);
        addon_tasks::follow(mode.unwrap_or(Mode::Console))
    }

    /// Windows deletes no program that runs, but it renames it.
    fn leave(&self, root: &Path) -> Result<()> {
        std::env::set_current_dir(state_dir())?;
        let own = std::env::current_exe()?;
        if !running::is_in(root, &own) {
            return Ok(());
        }
        let beside = root.with_file_name(REMOVED);
        std::fs::rename(&own, &beside).with_context(|| beside.display().to_string())?;
        shell::delete_at_next_start(&beside)
    }

    fn is_administrator(&self) -> bool {
        token::is_administrator()
    }

    /// With the player's rights: it is a browser.
    fn open_wizard(&self, release: &Path, address: &str) -> Result<()> {
        let mut name = [0_u8; 16];
        getrandom::fill(&mut name).map_err(|error| anyhow!("no random number: {error}"))?;
        let name = format!(r"Local\GameCore-{:032x}", u128::from_ne_bytes(name));
        let launch = Launch {
            program: release.join(r"shell\GameCore.exe"),
            args: vec![address.into()],
            env: EnvChange { set: vec![(SESSION_VARIABLE.into(), name.into())], remove: vec![] },
            folder: Some(release.to_owned()),
            log: None,
            as_user: true,
            held_script: None,
            sound_id: None,
            is_call: false,
        };
        let machine = platform::real();
        let window = machine.processes.spawn(launch);
        let window = window.map_err(|error| anyhow!("the installer's window does not open: {error:?}"))?;
        // A PC that is slow to open it has given the front to another program by then, and only the window in
        // front hears a pad.
        std::thread::spawn(move || {
            let how = Present { fullscreen: None, first_window: WINDOW_LIMIT };
            if let Err(error) = machine.game_windows.present(&*window, &how, &Cancel::default()) {
                log::warn!("the installer's window may be behind another one: {error:?}");
            }
        });
        Ok(())
    }

    fn check_logon_password(&self, player: &str, password: &Secret) -> Option<bool> {
        steps::sign_in::is_password_of(player, password)
    }

    fn defender_lock(&self) -> Option<&'static str> {
        steps::defender::locks(true).first().map(|lock| lock.page)
    }

    fn open_defender(&self, page: &str) -> Result<()> {
        shell::open(&format!("windowsdefender://{page}"))
    }

    fn restart_pc(&self) -> Result<()> {
        steps::tool("shutdown.exe", &["/r", "/t", "0"], std::time::Duration::from_secs(30)).map(drop)
    }
}

#[cfg(test)]
mod tests;
