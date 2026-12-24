//! GameCore stopped, started again and brought to another version, around the moves the engine makes.

use std::{fs, path::Path, time::Duration};

use anyhow::{Context, Result, bail};
use platform::files;

use super::{
    Linux,
    file_steps::{self, text},
    input::Input,
    menu,
    pc::{Pc, fill},
    root_programs::{DOWNLOADS, RootPrograms, SESSION, SETUP},
    session::{
        runtime::root_begins,
        user_units::{INTERFACE, TARGET},
    },
    sudoers::Sudoers,
    web_front::WebFront,
    written::{Wanted, remove, write},
};
use crate::{
    command::command,
    record::Record,
    release,
    settings::Settings,
    system::{Said, Step, SystemSetup},
};

const SERVER: &str = "gamecore-backend.service";
const GUARD: &str = "/etc/systemd/system/gamecore-guard.service";
const UNITS: &str = "/etc/systemd/system";
const UPDATE: &str = "gamecore-update.service";
/// The first start of a version brings the player's files to it.
const STARTING: Duration = Duration::from_secs(180);
/// The session of the edition before, which ends as soon as its interface is stopped.
const FORMER_SESSION: &str = "/usr/local/bin/gamecore-session";
/// Gone with the start of the PC, as what it says.
const SCREEN_OFF: &str = "/run/gamecore/screen-off";

pub fn installed(pc: &Pc) -> Result<Option<Settings>> {
    Settings::installed(&Record::open(&pc.system.state_dir())?, &pc.system.facts())
}

fn runs_for_the_player(pc: &Pc, settings: &Settings, unit: &str) -> bool {
    let asked = pc.ask_as_player(settings, "systemctl", &["--user", "is-active", "--quiet", unit]);
    asked.is_ok_and(|answer| answer.is_success())
}

pub fn is_open(pc: &Pc) -> bool {
    installed(pc).ok().flatten().is_some_and(|settings| runs_for_the_player(pc, &settings, INTERFACE))
}

/// Caddy stays: it shows nothing of its own. So do the addons, which live in the player's folder.
pub fn stop_all(pc: &Pc) -> Result<()> {
    // First: the session would take an interface that is gone for one the player closed.
    root_begins(pc, true)?;
    if let Some(settings) = installed(pc)? {
        if pc.file(FORMER_SESSION).exists() && runs_for_the_player(pc, &settings, TARGET) {
            write(&pc.file(SCREEN_OFF), b"", 0o644)?;
            pc.must("systemctl", &["stop", "display-manager.service"])?;
        }
        // Refused where nobody is signed in.
        pc.ask_as_player(&settings, "systemctl", &["--user", "stop", INTERFACE])?;
    }
    if pc.file("/etc/systemd/system/gamecore-backend.service").exists() {
        pc.must("systemctl", &["stop", SERVER])?;
    }
    Ok(())
}

pub fn start_all(pc: &Pc) -> Result<()> {
    pc.must_for("systemctl", &["start", SERVER], STARTING, &|_| {})?;
    if let Some(settings) = installed(pc)? {
        pc.ask_as_player(&settings, "systemctl", &["--user", "daemon-reload"])?;
        // Only into a session that is open: the next one starts it by itself. Spec 11 R76.
        if runs_for_the_player(pc, &settings, TARGET) {
            pc.ask_as_player(&settings, "systemctl", &["--user", "reset-failed", INTERFACE])?;
            let started = pc.ask_as_player(&settings, "systemctl", &["--user", "start", INTERFACE])?;
            if !started.is_success() {
                bail!("the interface: {}", started.complaint());
            }
        }
    }
    if remove(&pc.file(SCREEN_OFF))? {
        pc.must("systemctl", &["start", "--no-block", "display-manager.service"])?;
    }
    root_begins(pc, false)
}

pub fn interface_is_shown(pc: &Pc) -> Option<bool> {
    let settings = installed(pc).ok()??;
    let mut asked = command(Path::new(SESSION)).ok()?;
    asked.arg("is-shown");
    let mut asked = pc.system.as_player(&settings, asked);
    match pc.system.run(&mut asked, Duration::from_secs(20), &mut |_| {}).ok()?.code {
        Some(0) => Some(true),
        Some(1) => Some(false),
        _ => None,
    }
}

/// The steps that only write files, which a version brings with it. None asks the network.
fn steps(pc: &Pc) -> Vec<Box<dyn Step>> {
    vec![
        Box::new(RootPrograms(pc.clone())),
        Box::new(Sudoers(pc.clone())),
        Box::new(Input(pc.clone())),
        Box::new(file_steps::server(pc)),
        Box::new(WebFront(pc.clone())),
        Box::new(file_steps::full_speed(pc)),
        Box::new(file_steps::rest_mode(pc)),
        Box::new(menu::menu(pc)),
        Box::new(file_steps::session_entry(pc)),
    ]
}

/// `running`: this program. After a return to the version before it is not that of the program folder, and
/// only a version knows its own units.
pub fn refresh(pc: &Pc, root: &Path, running: &Path) -> Result<()> {
    let mut record = Record::open(&pc.system.state_dir())?;
    let Some(settings) = Settings::installed(&record, &pc.system.facts())? else {
        bail!("the install record does not say where GameCore is");
    };
    if settings.root != root {
        bail!("GameCore is installed in {}, not in {}", settings.root.display(), root.display());
    }
    let mut failed = Vec::new();
    for step in steps(pc).iter().filter(|step| step.is_recorded(&record)).collect::<Vec<_>>() {
        let done = step.plan(&settings, &record).and_then(|changes| {
            if changes.is_empty() { Ok(()) } else { step.apply(&settings, &mut record, &tell) }
        });
        if let Err(error) = done {
            // An extra that fails is no reason to give a good version up.
            if step.is_core() {
                failed.push(format!("{}: {error:#}", step.label()));
            } else {
                tell(Said::Warning(format!("{}: {error:#}", step.label())));
            }
        }
        if step.name() == "root-programs" && failed.is_empty() && !is_same(running, &pc.file(SETUP))? {
            let mut other = command(&pc.file(SETUP))?;
            other.args(["refresh", "--root"]).arg(root);
            let answer = pc.system.run(&mut other, STARTING, &mut |line| println!("{line}"))?;
            if !answer.is_success() {
                bail!("its own installer refused: {}", answer.complaint());
            }
            return Ok(());
        }
    }
    if failed.is_empty() { Ok(()) } else { bail!("{}", failed.join("; ")) }
}

fn tell(said: Said) {
    if let Said::Line(text) | Said::Warning(text) = said {
        println!("{text}");
    }
}

fn is_same(one: &Path, other: &Path) -> Result<bool> {
    let read = |path: &Path| fs::read(path).with_context(|| path.display().to_string());
    Ok(read(one)? == read(other)?)
}

/// The job that puts a cut update right before anything of GameCore starts.
pub fn guard(pc: &Pc, is_on: bool) -> Result<()> {
    let unit = "gamecore-guard.service";
    if is_on {
        let settings = installed(pc)?.context("the install record does not say where GameCore is")?;
        let wanted = Wanted::new(GUARD, fill(text!("gamecore-guard.service"), &settings)?);
        write(&pc.file(GUARD), &wanted.content, wanted.mode)?;
        pc.must("systemctl", &["daemon-reload"])?;
        pc.must("systemctl", &["enable", unit])?;
        // What `enable` made is only in memory, and it is a power cut that needs it.
        let links = ["multi-user", "graphical"].map(|at| format!("{UNITS}/{at}.target.wants/{unit}"));
        let links: Vec<_> = links.iter().map(|link| pc.file(link)).filter(|link| link.exists()).collect();
        return files::flush(&links).context(unit);
    }
    if pc.file(GUARD).exists() {
        pc.must("systemctl", &["disable", unit])?;
        remove(&pc.file(GUARD))?;
        pc.must("systemctl", &["daemon-reload"])?;
    }
    Ok(())
}

/// By a unit of its own: whatever the server started would end with it.
pub fn hand_over(pc: &Pc, archive: &Path) -> Result<()> {
    if Linux.is_administrator() {
        let archive = archive.to_string_lossy();
        let words = ["--collect", "--no-block", "--unit=gamecore-update-now", "--", SETUP, "apply", &archive];
        return pc.must("systemd-run", &words).map(drop);
    }
    if archive != Path::new(DOWNLOADS).join(release::asset(platform::Os::Linux)) {
        bail!("{} is not where an update is taken from", archive.display());
    }
    pc.must("sudo", &["-n", "/usr/bin/systemctl", "start", "--no-block", UPDATE]).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux::{
        root_programs::tests::put_release,
        testing::{pc, settings},
    };

    fn installed_pc() -> (tempfile::TempDir, Pc, std::sync::Arc<crate::fake::FakeSystem>, Settings) {
        let (folder, pc, fake) = pc();
        let settings = settings(folder.path());
        fs::create_dir_all(pc.system.state_dir()).unwrap();
        Record::open(&pc.system.state_dir()).unwrap().set_settings(settings.to_keep()).unwrap();
        (folder, pc, fake, settings)
    }

    // spec 11 R75, R76
    #[test]
    fn the_interface_comes_back_only_into_an_open_session() {
        let (_folder, pc, fake, _) = installed_pc();
        write(&pc.file("/etc/systemd/system/gamecore-backend.service"), b"", 0o644).unwrap();
        stop_all(&pc).unwrap();
        let at_work = pc.text("/run/gamecore/at-work").unwrap().unwrap();
        assert_eq!(at_work, std::process::id().to_string());
        start_all(&pc).unwrap();
        assert!(pc.text("/run/gamecore/at-work").unwrap().is_none());
        assert!(fake.asked().contains(&"/usr/bin/systemctl --user start gamecore-ui.service".to_owned()));
        fake.behave(|pc| pc.failing.push("is-active --quiet gamecore-session.target".into()));
        start_all(&pc).unwrap();
        let asked = fake.asked();
        assert!(
            !asked.iter().any(|line| line.contains("start gamecore-ui") || line.contains("display-manager"))
        );
    }

    #[test]
    fn the_session_of_the_edition_before_does_not_sign_in_again_in_the_middle() {
        let (_folder, pc, fake, _) = installed_pc();
        write(&pc.file(FORMER_SESSION), b"", 0o755).unwrap();
        stop_all(&pc).unwrap();
        assert!(fake.asked().contains(&"/usr/bin/systemctl stop display-manager.service".to_owned()));
        start_all(&pc).unwrap();
        let screen = "/usr/bin/systemctl start --no-block display-manager.service";
        assert_eq!(fake.asked().last().unwrap(), screen);
    }

    #[test]
    fn a_version_is_refreshed_by_its_own_program_and_only_with_what_was_installed() {
        let (_folder, pc, fake, settings) = installed_pc();
        put_release(&settings.root);
        let ours = settings.root.join("bin/gamecore-setup");
        let mut record = Record::open(&pc.system.state_dir()).unwrap();
        for step in ["root-programs", "server"] {
            record.note(step, "applied", true).unwrap();
        }
        refresh(&pc, &settings.root, &ours).unwrap();
        assert!(pc.file("/etc/systemd/user/gamecore-ui.service").exists());
        assert!(!pc.file("/etc/udev/rules.d/99-gamecore-input.rules").exists());
        assert!(!fake.asked().iter().any(|line| line.contains("refresh")));
        // The version before came back, and this is the program of the other one.
        write(&ours, b"the version before", 0o755).unwrap();
        let other = settings.root.join("bin/gamecore-helper");
        refresh(&pc, &settings.root, &other).unwrap();
        assert!(fake.asked().last().unwrap().contains("gamecore-setup refresh --root"));
        assert!(refresh(&pc, Path::new("/elsewhere"), &ours).is_err());
    }

    #[test]
    fn the_guard_is_there_for_the_time_of_a_change() {
        let (_folder, pc, fake, settings) = installed_pc();
        guard(&pc, true).unwrap();
        let unit = pc.text(GUARD).unwrap().unwrap();
        assert!(unit.contains(&format!("RequiresMountsFor={}\n", settings.root.display())));
        assert!(fake.asked().last().unwrap().ends_with("enable gamecore-guard.service"));
        guard(&pc, false).unwrap();
        guard(&pc, false).unwrap();
        assert!(!pc.file(GUARD).exists());
        assert_eq!(fake.asked().len(), 2);
    }

    #[test]
    fn only_the_known_archive_is_handed_over_to_root() {
        let (_folder, pc, fake) = pc();
        assert!(hand_over(&pc, Path::new("/home/player/evil.tar.gz")).is_err());
        hand_over(&pc, Path::new("/var/cache/gamecore/gamecore-ota.tar.gz")).unwrap();
        let line = "/usr/bin/sudo -n /usr/bin/systemctl start --no-block gamecore-update.service";
        assert_eq!(fake.asked(), [line]);
    }
}
