//! Caddy, the only door of this PC for the home network, as a service: the web access works before anybody
//! signs in. Spec 11 §1.10.

use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, bail};

use crate::{
    command::{command, run},
    record::Record,
    settings::{Mode, Settings},
    system::{Said, Say, Step},
    update::plan,
    windows::{
        fetch::{Source, Workshop},
        folders, state_dir,
        win32::{
            registry::{self, Data},
            services::{self, New, Start},
        },
    },
};

pub const SERVICE: &str = "GameCoreCaddy";
const KEY: &str = r"HKLM:\SYSTEM\CurrentControlSet\Services\GameCoreCaddy";
const VERSION: &str = "2.11.7";
/// The sum is the one of `caddy_2.11.7_checksums.txt`, published with it.
const SOURCE: Source = Source {
    url: "https://github.com/caddyserver/caddy/releases/download/v2.11.7/caddy_2.11.7_windows_amd64.zip",
    sha512: "c308154504e53755958ffc62d8a2657ab17eefd6dd25c45dbb2c3d93d29519971f77ca652f7d0f2bcb7f980b9ba3822478865e29969d0272d7613550a43152b1",
};
/// Not the 5 s of Linux: Windows takes Caddy's stop for a crash too, and an update needs that minute.
const AFTER_A_CRASH: Duration = Duration::from_secs(60);
const STOP_LIMIT: Duration = Duration::from_secs(30);

pub struct WebAccess;

/// What a PC has, against what it should have.
struct Wanted {
    program: PathBuf,
    command: String,
    start: Start,
    environment: Data,
}

impl Wanted {
    fn new(settings: &Settings) -> Self {
        let program = program(&settings.root);
        let data = data();
        Self {
            command: format!(
                r#""{}" run --config "{}" --adapter caddyfile"#,
                program.display(),
                caddyfile(&settings.root).display()
            ),
            program,
            // The one of an application opens and closes with it.
            start: if settings.mode == Mode::Console { Start::Automatic } else { Start::Manual },
            // Caddy reads the XDG names on Windows too: its authority stays out of the profile of SYSTEM.
            environment: Data::List(vec![
                format!("XDG_DATA_HOME={}", data.display()),
                format!("XDG_CONFIG_HOME={}", data.display()),
                format!("GAMECORE_BACKEND_PORT={}", settings.port),
                format!("GAMECORE_LAN_PORT={}", settings.lan_port),
            ]),
        }
    }

    fn has_environment(&self) -> Result<bool> {
        Ok(registry::read(KEY, "Environment")?.as_ref() == Some(&self.environment))
    }

    fn after_a_crash(&self) -> Option<Duration> {
        // It came back behind a closed GameCore.
        (self.start == Start::Automatic).then_some(AFTER_A_CRASH)
    }
}

fn program(root: &Path) -> PathBuf {
    root.join(r"caddy\caddy.exe")
}

fn caddyfile(root: &Path) -> PathBuf {
    root.join(r"install\Caddyfile")
}

/// The authority every phone of the house was told to trust once: kept through every reinstall.
fn data() -> PathBuf {
    state_dir().join("caddy")
}

/// One that does not start, as a cut install leaves it, is not there.
fn is_ready(program: &Path) -> bool {
    let asked = || -> Result<bool> {
        let answer = run(command(program)?.arg("version"), Duration::from_secs(60), &mut |_| {})?;
        Ok(answer.stdout.trim_start_matches('v').split_whitespace().next() == Some(VERSION))
    };
    program.is_file() && asked().unwrap_or(false)
}

impl Step for WebAccess {
    fn name(&self) -> &'static str {
        "install-caddy"
    }

    fn label(&self) -> &'static str {
        "Web access"
    }

    fn weight(&self) -> u32 {
        3
    }

    fn is_core(&self) -> bool {
        false
    }

    fn plan(&self, settings: &Settings, _record: &Record) -> Result<Vec<String>> {
        let wanted = Wanted::new(settings);
        let mut changes = Vec::new();
        if !is_ready(&wanted.program) {
            changes.push(format!("download Caddy {VERSION} to {}", settings.root.join("caddy").display()));
        }
        match services::config(SERVICE)? {
            None => changes.push(format!("make the service {SERVICE}")),
            Some((start, command)) if start != wanted.start || command != wanted.command => {
                let when = if wanted.start == Start::Automatic { "with Windows" } else { "with GameCore" };
                changes.push(format!("start the service {SERVICE} {when}, from {}", settings.root.display()));
            }
            Some(_) => {}
        }
        if !wanted.has_environment()? {
            changes.push(format!(
                "open port {} of the web access, for the server on port {}",
                settings.lan_port, settings.port
            ));
        }
        let is_running = services::is_running(SERVICE)?;
        match settings.mode {
            Mode::Console if !is_running => changes.push(format!("start the service {SERVICE}")),
            Mode::Application if is_running => {
                changes.push(format!("stop {SERVICE} until GameCore is opened"))
            }
            _ => {}
        }
        Ok(changes)
    }

    fn apply(&self, settings: &Settings, record: &mut Record, say: Say) -> Result<()> {
        super::need(&caddyfile(&settings.root))?;
        let wanted = Wanted::new(settings);
        let mut has_changed = false;
        // SYSTEM runs it.
        folders::protect(&settings.root, false)?;
        if !is_ready(&wanted.program) {
            stop()?;
            bring(&settings.root, &wanted.program, say)?;
            has_changed = true;
        }
        match services::config(SERVICE)? {
            None => {
                record.note(self.name(), "service", SERVICE)?;
                services::create(&New {
                    name: SERVICE,
                    shown: "GameCore Caddy",
                    description: "GameCore: web access from the home network",
                    command: &wanted.command,
                    start: wanted.start,
                    group: "",
                })?;
                has_changed = true;
            }
            Some((start, command)) if start != wanted.start || command != wanted.command => {
                services::change(SERVICE, wanted.start, Some(&wanted.command))?;
                has_changed = true;
            }
            Some(_) => {}
        }
        services::restart_after_a_crash(SERVICE, wanted.after_a_crash())?;
        // It holds the key of that authority.
        folders::protect(&data(), true)?;
        if !wanted.has_environment()? {
            registry::write(KEY, "Environment", &wanted.environment)?;
            has_changed = true;
        }
        if settings.mode == Mode::Application {
            return stop();
        }
        if has_changed {
            stop()?;
        }
        if !services::is_running(SERVICE)? && !services::start(SERVICE)? {
            bail!("the service {SERVICE} is switched off on this PC");
        }
        Ok(())
    }

    fn undo(&self, record: &Record, say: Say) -> Result<()> {
        if services::exists(SERVICE)? {
            stop()?;
            services::delete(SERVICE)?;
        }
        if let Some(root) = record.setting("CodeRoot") {
            let folder = Path::new(root).join("caddy");
            if folder.exists() {
                fs::remove_dir_all(&folder).with_context(|| folder.display().to_string())?;
            }
        }
        say(Said::Line(format!(
            "The certificates stay in {}: phones that trust them go on after a reinstall",
            data().display()
        )));
        Ok(())
    }
}

pub fn start() -> Result<()> {
    if services::exists(SERVICE)? { services::start(SERVICE).map(drop) } else { Ok(()) }
}

pub fn stop() -> Result<()> {
    if services::exists(SERVICE)? { services::stop(SERVICE, STOP_LIMIT) } else { Ok(()) }
}

fn bring(root: &Path, program: &Path, say: Say) -> Result<()> {
    if let Some(folder) = program.parent() {
        fs::create_dir_all(folder)?;
    }
    // An update moves the whole folder of the Python edition away, this program with it: no second download.
    let former = self::program(&root.join(plan::WORK).join("previous"));
    let copied = if is_ready(&former) {
        fs::copy(former, program)
    } else {
        let workshop = Workshop::new("caddy.new")?;
        let unpacked = workshop.bring(&SOURCE, say)?;
        fs::copy(unpacked.join("caddy.exe"), program)
    };
    copied.with_context(|| program.display().to_string())?;
    if !is_ready(program) {
        bail!("{} does not start on this PC", program.display());
    }
    Ok(())
}

/// Before an update ends everything of the program folder. A console installed with 5 s gets its minute.
pub fn stop_for_an_update() -> Result<()> {
    let Some((start, _)) = services::config(SERVICE)? else { return Ok(()) };
    if start == Start::Automatic {
        services::restart_after_a_crash(SERVICE, Some(AFTER_A_CRASH))?;
    }
    stop()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows::tests::settings;

    // spec 11 R34
    #[test]
    fn a_program_that_was_cut_is_not_there() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("caddy.exe");
        assert!(!is_ready(&program));
        fs::write(&program, "MZ").unwrap();
        assert!(!is_ready(&program));
    }

    // spec 11 R33
    #[test]
    fn the_authority_stays_where_it_was_and_nobody_reaches_the_admin_interface() {
        let wanted = Wanted::new(&settings());
        let Data::List(environment) = &wanted.environment else { panic!("not a list") };
        assert!(environment[0].starts_with("XDG_DATA_HOME=") && environment[0].ends_with(r"\GameCore\caddy"));
        assert_eq!(environment[2..], ["GAMECORE_BACKEND_PORT=8765", "GAMECORE_LAN_PORT=8443"]);
        assert_eq!(
            environment.len(),
            4,
            "the Caddyfile keeps the admin interface off when nobody says a thing"
        );
        assert_eq!(wanted.after_a_crash(), Some(AFTER_A_CRASH));
    }

    // spec 11 R77
    #[test]
    fn the_web_access_of_an_application_waits_for_it() {
        let mut settings = settings();
        settings.mode = Mode::Application;
        let wanted = Wanted::new(&settings);
        assert_eq!((wanted.start, wanted.after_a_crash()), (Start::Manual, None));
    }
}
