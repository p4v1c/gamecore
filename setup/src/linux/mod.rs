//! Installing on Linux: Arch Linux and Manjaro.

mod account;
mod data_volume;
mod file_steps;
mod former;
mod graphics;
mod input;
mod menu;
mod network_name;
mod packages;
mod pc;
mod replacing;
mod root_programs;
mod services;
mod session;
mod sign_in;
mod sudoers;
#[cfg(test)]
mod testing;
mod web_front;
#[cfg(test)]
mod whole_pc;
mod written;

use std::{
    env, fs,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    sync::{Arc, OnceLock},
    thread,
};

use anyhow::{Context, Result, bail};
use platform::Os;
use rustix::process::{geteuid, getuid};

use self::{pc::Pc, root_programs::DOWNLOADS};
use crate::{
    command::command,
    release,
    secret::Secret,
    settings::{Facts, Settings},
    steps::Common,
    system::{Step, SystemSetup},
};

pub struct Linux;

/// `gamecore-session <arguments>`.
pub fn session(arguments: &[String]) -> ExitCode {
    session::run(arguments)
}

fn here() -> Pc {
    Pc::new(Arc::new(Linux))
}

/// Who sits at the PC: whoever asked for root's rights, or the account of this program.
fn player() -> Option<String> {
    static FOUND: OnceLock<Option<String>> = OnceLock::new();
    let find = || {
        let given = |name| env::var(name).ok().filter(|value| !value.is_empty());
        let who = match (given("SUDO_USER"), given("PKEXEC_UID")) {
            _ if !geteuid().is_root() => getuid().as_raw().to_string(),
            (Some(name), _) => name,
            (None, Some(number)) => number,
            (None, None) => return None,
        };
        let account = account::find(&here(), &who).ok()??;
        (account.uid != 0).then_some(account.name)
    };
    FOUND.get_or_init(find).clone()
}

/// The name of this system and those it is made from.
fn families(pc: &Pc) -> Result<Vec<String>> {
    let text = pc.text("/etc/os-release")?.unwrap_or_default();
    let of = |line: &str| {
        let value = line.strip_prefix("ID=").or_else(|| line.strip_prefix("ID_LIKE="))?;
        Some(value.trim_matches('"').split(' ').map(str::to_owned).collect::<Vec<_>>())
    };
    Ok(text.lines().filter_map(of).flatten().collect())
}

/// Manjaro names its kernels and their drivers its own way.
fn is_manjaro(pc: &Pc) -> Result<bool> {
    Ok(families(pc)?.iter().any(|name| name == "manjaro"))
}

fn check(pc: &Pc) -> Result<()> {
    let is_known = families(pc)?.iter().any(|name| ["arch", "manjaro"].contains(&name.as_str()));
    if !is_known || !pc.has("pacman") {
        bail!("GameCore installs on Arch Linux, Manjaro and the systems made from them, and this is none");
    }
    if !pc.file("/run/systemd/system").is_dir() {
        bail!("GameCore needs a PC started by systemd");
    }
    Ok(())
}

fn steps(pc: &Pc, common: Common) -> Vec<Box<dyn Step>> {
    let [bluetooth, web, network_name, ssh, speed] = services::all(pc);
    vec![
        Box::new(account::PlayerAccount(pc.clone())),
        Box::new(packages::Packages(pc.clone())),
        Box::new(packages::Extras(pc.clone())),
        Box::new(graphics::Graphics(pc.clone())),
        Box::new(data_volume::DataVolume(pc.clone())),
        common.program_files,
        Box::new(former::Former(pc.clone())),
        Box::new(root_programs::RootPrograms(pc.clone())),
        common.data_folder,
        common.bios_folder,
        Box::new(sudoers::Sudoers(pc.clone())),
        Box::new(input::Input(pc.clone())),
        Box::new(file_steps::server(pc)),
        Box::new(web_front::WebFront(pc.clone())),
        Box::new(web),
        Box::new(web_front::Trust(pc.clone())),
        Box::new(network_name),
        Box::new(network_name::NetworkName(pc.clone())),
        Box::new(bluetooth),
        Box::new(ssh),
        Box::new(speed),
        Box::new(file_steps::full_speed(pc)),
        Box::new(file_steps::rest_mode(pc)),
        common.web_password,
        common.emulators,
        common.addons,
        common.media_index,
        Box::new(former::FormerEmulators(pc.clone())),
        Box::new(menu::menu(pc)),
        Box::new(menu::PlayerFiles(pc.clone())),
        Box::new(file_steps::session_entry(pc)),
        Box::new(sign_in::SignIn(pc.clone())),
    ]
}

impl SystemSetup for Linux {
    fn facts(&self) -> Facts {
        Facts {
            os: Os::Linux,
            player: player(),
            root: PathBuf::from("/opt/GameCore"),
            data: PathBuf::from("/userdata"),
        }
    }

    fn check_system(&self) -> Result<()> {
        check(&here())
    }

    fn state_dir(&self) -> PathBuf {
        PathBuf::from("/var/lib/gamecore")
    }

    fn prepare_state_dir(&self) -> Result<()> {
        if !self.is_administrator() {
            bail!("this changes the system: run it with sudo");
        }
        let state = self.state_dir();
        fs::create_dir_all(&state).with_context(|| state.display().to_string())?;
        pc::refuse_a_place_of_others(&state)?;
        fs::set_permissions(&state, fs::Permissions::from_mode(0o755))?;
        // Whoever can open it can hold it.
        let lock = state.join("setup.lock");
        if lock.exists() {
            fs::set_permissions(&lock, fs::Permissions::from_mode(0o600))?;
        }
        Ok(())
    }

    fn protect(&self, folder: &Path) -> Result<()> {
        let (pc, folder) = (here(), folder.to_string_lossy());
        pc.must("chown", &["-hR", "root:root", "--", &folder])?;
        pc.must("chmod", &["-R", "go-w", "--", &folder]).map(drop)
    }

    fn steps(&self, common: Common) -> Vec<Box<dyn Step>> {
        steps(&here(), common)
    }

    fn is_open(&self) -> bool {
        replacing::is_open(&here())
    }

    fn stop_all(&self, _root: &Path) -> Result<()> {
        replacing::stop_all(&here())
    }

    fn start_all(&self, _root: &Path) -> Result<()> {
        replacing::start_all(&here())
    }

    fn interface_is_shown(&self) -> Option<bool> {
        replacing::interface_is_shown(&here())
    }

    fn refresh(&self, root: &Path) -> Result<()> {
        // By the file it was started from: that one may have been replaced since.
        replacing::refresh(&here(), root, Path::new("/proc/self/exe"))
    }

    fn guard(&self, is_on: bool) -> Result<()> {
        replacing::guard(&here(), is_on)
    }

    fn hand_over(&self, archive: &Path) -> Result<()> {
        replacing::hand_over(&here(), archive)
    }

    /// Not the player's for root: a link there would make root write somewhere else.
    fn download_dir(&self) -> PathBuf {
        if !self.is_administrator() {
            return PathBuf::from(DOWNLOADS);
        }
        let own = self.state_dir().join("download");
        if let Err(error) = fs::create_dir_all(&own) {
            log::warn!("{}: {error}", own.display());
        }
        own
    }

    fn as_player(&self, settings: &Settings, command: Command) -> Command {
        match account::find(&here(), &settings.player) {
            Ok(Some(account)) => account::lent_to(&account, command),
            // Never in root's own: `runuser` says that there is no such account.
            _ if self.is_administrator() => {
                let mut refused = Command::new("/usr/bin/runuser");
                refused.args(["-u", &settings.player, "--", "/usr/bin/false"]);
                refused
            }
            _ => command,
        }
    }

    fn check_account(&self, settings: &Settings) -> Result<()> {
        account::of(&here(), settings).map(drop)
    }

    fn give_to_player(&self, settings: &Settings, folder: &Path) -> Result<()> {
        let account = account::of(&here(), settings)?;
        let owner = format!("{}:{}", account.uid, account.gid);
        here().must("chown", &["-hR", &owner, "--", &folder.to_string_lossy()]).map(drop)
    }

    fn is_the_players(&self, settings: &Settings, folder: &Path) -> bool {
        // An account that is still to be made owns nothing: its step comes first.
        let Ok(Some(account)) = account::find(&here(), &settings.player) else { return true };
        fs::metadata(folder).map_or(true, |found| found.uid() == account.uid)
    }

    fn open_player_services(&self, settings: &Settings) {
        if !self.is_administrator() {
            return;
        }
        // A refusal is told by the hook that needs them.
        if let Ok(Some(account)) = account::find(&here(), &settings.player) {
            let _ = here().ask("systemctl", &["start", &account::services(&account)]);
        }
    }

    fn addon_python(&self, _data: &Path, _refresh: bool) -> Result<Option<PathBuf>> {
        Ok(None)
    }

    fn addon_was_installed(&self, _data: &Path) -> Result<()> {
        let pc = here();
        let Some(settings) = replacing::installed(&pc)? else { return Ok(()) };
        let mut adopt = command(Path::new(root_programs::SESSION))?;
        adopt.arg("adopt");
        let mut adopt = self.as_player(&settings, adopt);
        let answer = self.run(&mut adopt, std::time::Duration::from_secs(120), &mut |_| {})?;
        if !answer.is_success() {
            bail!("the addon was installed, and starts with the PC: {}", answer.complaint());
        }
        Ok(())
    }

    fn is_administrator(&self) -> bool {
        geteuid().is_root()
    }

    fn open_wizard(&self, release: &Path, address: &str) -> Result<()> {
        let pc = here();
        let who = player().context("nobody sits at this PC: use gamecore-setup install")?;
        let account = account::find(&pc, &who)?.context("this account is gone")?;
        let mut shell = command(&release.join(release::shell(Os::Linux)))?;
        shell.args(["--ozone-platform=x11", address]);
        for name in ["DISPLAY", "XAUTHORITY", "WAYLAND_DISPLAY"] {
            if let Some(value) = env::var_os(name) {
                shell.env(name, value);
            }
        }
        let mut shell = account::lent_to(&account, shell);
        let mut window =
            shell.stdin(Stdio::null()).spawn().context("the window of the installer does not open")?;
        // The wizard sees by itself that nobody watches any more.
        thread::spawn(move || window.wait());
        Ok(())
    }

    fn check_logon_password(&self, _player: &str, _password: &Secret) -> Option<bool> {
        None
    }

    fn restart_pc(&self) -> Result<()> {
        here().must("systemctl", &["reboot"]).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux::{testing::pc, written::write};

    // spec 11 R20
    #[test]
    fn another_distribution_is_refused() {
        let (_folder, pc, _) = pc();
        for path in ["/usr/bin/pacman", "/run/systemd/system/x"] {
            write(&pc.file(path), b"", 0o755).unwrap();
        }
        for (text, is_known) in [
            ("NAME=\"Manjaro Linux\"\nID=manjaro\nID_LIKE=arch\n", true),
            ("ID=arch\n", true),
            ("ID=\"endeavouros\"\nID_LIKE=\"arch linux\"\n", true),
            ("ID=debian\nVERSION_ID=12\n", false),
            ("", false),
        ] {
            write(&pc.file("/etc/os-release"), text.as_bytes(), 0o644).unwrap();
            assert_eq!(check(&pc).is_ok(), is_known, "{text}");
            assert_eq!(is_manjaro(&pc).unwrap(), text.contains("ID=manjaro"));
        }
        std::fs::remove_file(pc.file("/usr/bin/pacman")).unwrap();
        write(&pc.file("/etc/os-release"), b"ID=arch\n", 0o644).unwrap();
        assert!(check(&pc).is_err());
    }

    /// Their names are in the records of installed PCs, and their order is what keeps a PC whole.
    #[test]
    fn the_steps_have_one_name_each_and_the_desktop_is_replaced_last() {
        let (_folder, pc, _) = pc();
        let all = steps(&pc, crate::steps::common(&pc.system, None));
        let names: Vec<_> = all.iter().map(|step| step.name()).collect();
        let mut once = names.clone();
        once.sort_unstable();
        once.dedup();
        assert_eq!(once.len(), names.len());
        let at = |name: &str| names.iter().position(|known| *known == name).unwrap();
        assert_eq!(at("sign-in"), names.len() - 1);
        assert!(all.iter().last().unwrap().replaces_the_desktop());
        for (first, then) in [
            ("packages", "program-files"),
            ("data-volume", "data-folder"),
            ("program-files", "root-programs"),
            ("root-programs", "rights"),
            ("rights", "emulators"),
            ("former-files", "root-programs"),
        ] {
            assert!(at(first) < at(then), "{first} before {then}");
        }
    }
}
