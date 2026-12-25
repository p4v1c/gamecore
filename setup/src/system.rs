//! What a system must offer to be installed on: one implementation in `linux/`, one in `windows/`, one in
//! `fake/`. The order of events, the record and the update are the same everywhere and are not here.

use std::{
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

use anyhow::Result;
use platform::Answer;

use crate::{
    record::Record,
    secret::Secret,
    settings::{Facts, Settings},
    steps::Common,
};

/// What the installer says while it works. The terminal prints it, the wizard draws it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Said {
    Progress {
        percent: u32,
        label: String,
    },
    Line(String),
    /// Something the player has to know at the end too: the install goes on.
    Warning(String),
}

pub type Say<'a> = &'a dyn Fn(Said);

/// What an uninstall takes away only when somebody asks for it. The player's files are not in this list: no
/// command of ours deletes them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Also {
    /// The programs of the emulators and applications.
    pub emulators: bool,
    /// Linux: the packages this installer brought, and nothing else needs.
    pub packages: bool,
    /// Linux: the account, when this installer made it.
    pub user: bool,
}

/// One thing the installer changes on a PC.
pub trait Step {
    /// Its name in the install record: never changed once released.
    fn name(&self) -> &'static str;
    /// Under the progress bar.
    fn label(&self) -> &'static str;
    /// Its share of the progress bar.
    fn weight(&self) -> u32 {
        1
    }
    /// Without it GameCore does not start. The others are extras: a failure leaves a console that works.
    fn is_core(&self) -> bool {
        true
    }
    /// Skipped, or undone, on a PC where GameCore is an application.
    fn is_console_only(&self) -> bool {
        false
    }
    /// Takes the desktop's place: only when every core step passed, or the PC would start into nothing.
    fn replaces_the_desktop(&self) -> bool {
        false
    }
    /// Undone only when all the others were: without the program nobody could try again.
    fn is_undone_last(&self) -> bool {
        false
    }
    /// Whether there is something of ours to undo. Also asks for what the former edition noted.
    fn is_recorded(&self, record: &Record) -> bool {
        record.step(self.name()).is_some()
    }

    /// Whether an uninstall undoes it. For a step whose work stays unless somebody asks.
    fn goes(&self, _also: Also) -> bool {
        true
    }

    /// What has to be right before anything at all is changed: asked of every step first.
    fn check(&self, _settings: &Settings) -> Result<()> {
        Ok(())
    }
    /// What `apply` would change, one sentence for each. Empty: all is as it should be. Changes nothing.
    fn plan(&self, settings: &Settings, record: &Record) -> Result<Vec<String>>;
    /// Notes in the record each value it replaces, **then** replaces it.
    fn apply(&self, settings: &Settings, record: &mut Record, say: Say) -> Result<()>;
    /// From the record alone. What is not in it is not ours.
    fn undo(&self, record: &Record, say: Say) -> Result<()>;
}

pub trait SystemSetup: Send + Sync {
    fn facts(&self) -> Facts;
    /// Another distribution, or a Windows too old. Not asked when GameCore is already there.
    fn check_system(&self) -> Result<()>;
    /// The record, the lock, the update's own folder. Only administrators write there.
    fn state_dir(&self) -> PathBuf;
    /// Makes it, and refuses one that another account made. On Windows nobody else may even open `setup.lock`
    /// there: whoever can read a file can lock it.
    fn prepare_state_dir(&self) -> Result<()>;
    /// Only administrators write in this folder of ours from now on, wherever the player put GameCore.
    fn protect(&self, folder: &Path) -> Result<()>;
    /// Every step, in the order they are applied: the system's own around the common ones.
    fn steps(&self, common: Common) -> Vec<Box<dyn Step>>;

    /// Whether GameCore's interface was opened, on a PC where it is an application.
    fn is_open(&self) -> bool;
    /// The server, the interface, the web access and the addons. Comes back when they have ended.
    fn stop_all(&self, root: &Path) -> Result<()>;
    fn start_all(&self, root: &Path) -> Result<()>;
    /// "Updating GameCore. Keep the PC on", over the whole screen, from before GameCore stops until it is back:
    /// the TV would be black for a minute or two. It belongs to this process and ends with it.
    fn update_notice(&self, _is_on: bool) {}
    /// `None`: this system cannot tell.
    fn interface_is_shown(&self) -> Option<bool>;
    /// Brings what lives outside the program folder to the version in it: units, tasks, helper.
    fn refresh(&self, root: &Path) -> Result<()>;
    /// The job of the next start-up that runs `<state>/update/gamecore-setup guard`.
    fn guard(&self, is_on: bool) -> Result<()>;
    /// Starts `gamecore-setup apply <archive>` with the rights it needs, so that it outlives the server.
    fn hand_over(&self, archive: &Path) -> Result<()>;
    /// Where the server's account may write a download.
    fn download_dir(&self) -> PathBuf;

    /// A command run in the player's account, or as this program where the player's programs have its rights.
    fn as_player(&self, settings: &Settings, command: Command) -> Command;
    /// The player's account as the hooks of an addon are told it: `DOMAIN\user` on Windows.
    fn account(&self, player: &str) -> String {
        player.to_owned()
    }
    /// An error names the account that this PC does not have.
    fn check_account(&self, settings: &Settings) -> Result<()>;
    /// What is in this folder of the player belongs to the player, who may change and delete it.
    fn give_to_player(&self, settings: &Settings, folder: &Path) -> Result<()>;
    /// Whether it is already. Windows asks nobody: a step of its own gives the rights each time.
    fn is_the_players(&self, _settings: &Settings, _folder: &Path) -> bool {
        true
    }
    /// Linux: with nobody signed in, as over the network, the services of the player's account do not run,
    /// and an addon can neither make its own nor take it away.
    fn open_player_services(&self, _settings: &Settings) {}
    /// Before the program folder is deleted, by a program that may run from it.
    fn leave(&self, _root: &Path) -> Result<()> {
        Ok(())
    }
    /// For the hooks of an addon. `None`: the one of the system is found by its name. `refresh`: nothing runs
    /// from the present one, which may be replaced.
    fn addon_python(&self, data: &Path, refresh: bool) -> Result<Option<PathBuf>>;
    /// A hook has run: what it registered follows the mode of this PC, not always the sign-in.
    fn addon_was_installed(&self, data: &Path) -> Result<()>;
    /// Services and tasks belong to an administrator here: an addon that brings one needs those rights.
    fn is_administrator(&self) -> bool;
    /// Shows the wizard in the shell of the release: a pad is enough.
    fn open_wizard(&self, release: &Path, address: &str) -> Result<()>;
    /// Of the player's account, for the automatic sign-in. `None`: it could not be checked.
    fn check_logon_password(&self, player: &str, password: &Secret) -> Option<bool>;
    fn restart_pc(&self) -> Result<()>;

    /// Runs a program for its answer. Only the fake one answers without running it.
    fn run(&self, command: &mut Command, limit: Duration, on_line: &mut dyn FnMut(&str)) -> Result<Answer> {
        crate::command::run(command, limit, on_line)
    }

    /// Ends what `run` runs, and it starts nothing more.
    fn stop_programs(&self) {
        crate::command::stop();
    }

    /// Windows: what only a person can switch off before Defender can go off, by its page in Windows Security:
    /// `threatsettings` or `smartapp`. `None`: nothing.
    fn defender_lock(&self) -> Option<&'static str> {
        None
    }

    /// Shows that page.
    fn open_defender(&self, _page: &str) -> Result<()> {
        anyhow::bail!("this system has no Defender")
    }
}

/// The PC this program runs on.
pub fn real() -> Box<dyn SystemSetup> {
    #[cfg(target_os = "linux")]
    return Box::new(crate::linux::Linux);
    #[cfg(windows)]
    return Box::new(crate::windows::Windows);
}
