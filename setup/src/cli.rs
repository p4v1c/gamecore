//! The subcommands of `gamecore-setup`.

use std::{
    env,
    io::Write,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::Arc,
};

use anyhow::{Context, Result, bail};

use crate::{
    addons::Addons,
    command::{LOGON_PASSWORD, WEB_PASSWORD, command},
    conf,
    engine::{self, Outcome, Request},
    move_data::move_data,
    release::{self, MANIFEST, VERSION},
    secret::Secret,
    settings::Settings,
    steps::PASSWORD_VARIABLE,
    system::{self, Also, Said, SystemSetup},
    update::{apply, fetch, guard},
    wizard,
};

const HELP: &str = "usage: gamecore-setup <command>

  install [--conf <file>] [--dry-run] [--only <step,step>] [KEY=value ...]
                              install or repair GameCore, or change a setting (CONSOLE_MODE=0)
  uninstall [--dry-run] [--remove-emulators] [--remove-packages] [--remove-user]
                              put this PC back as it was; games, saves and settings always stay.
                              --remove-emulators: the programs of the emulators and applications too
                              --remove-packages, --remove-user: on Linux, only what GameCore brought
  mode <console|application>  how GameCore starts, on a PC that has it
  wizard                      the same questions on the screen, with a pad
  addon <install|remove|update|list|auth-reset> [name] [--json]
  move-data --to <folder> [--from <folder>] [--copy] [USER_NAME=<account>]
                              copy the games of an old install out of the program folder.
                              USER_NAME: for root, on a PC that has no GameCore any more
  update [--force]            fetch the newest release and install it
  rollback                    go back to the version before
  check-password              0 when the password in GAMECORE_LOGON_PASSWORD opens the session, 2 when not

For GameCore itself: apply <archive>, guard, refresh [--root <folder>]

Passwords come from GAMECORE_SETUP_WEB_PASSWORD and GAMECORE_LOGON_PASSWORD, never from the command line.";

/// Words the wizard and a graphical front end read, when `GAMECORE_PROGRESS=1`.
const PROGRESS: &str = "@GC-PROGRESS@";
/// Whoever can list the processes reads a command line.
const SECRETS: [&str; 6] =
    ["WEB_PASSWORD", "TGDB_API_KEY", "SS_DEV_ID", "SS_DEV_PASSWORD", "SS_USER", "SS_PASSWORD"];

pub fn run(arguments: Vec<String>) -> ExitCode {
    let (name, rest) =
        arguments.split_first().map_or(("help", arguments.as_slice()), |(name, rest)| (name, rest));
    if ["help", "-h", "--help"].contains(&name) {
        println!("{HELP}");
        return ExitCode::SUCCESS;
    }
    let system: Arc<dyn SystemSetup> = system::real().into();
    match dispatch(&system, name, rest) {
        Ok(code) => code,
        Err(error) => {
            // One prefix for each family: the interface shows these lines as they are.
            let prefix = match name {
                "addon" => "[gamecore-addon] ",
                "update" | "apply" | "rollback" | "guard" => "[update] ",
                _ => "",
            };
            eprintln!("{prefix}ERROR: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn dispatch(system: &Arc<dyn SystemSetup>, name: &str, rest: &[String]) -> Result<ExitCode> {
    let mut rest = Arguments(rest.to_vec());
    match name {
        "install" => {
            let request = install_request(&mut rest)?;
            engine::install(system, request, &say).map(code)
        }
        "mode" => {
            let mode = match rest.next()?.as_str() {
                "console" => "1",
                "application" => "0",
                other => bail!("the mode is console or application, not '{other}'"),
            };
            let given = conf::Values::from([("CONSOLE_MODE".to_owned(), mode.to_owned())]);
            let request = Request {
                given,
                logon_password: secret(LOGON_PASSWORD),
                is_dry_run: rest.flag("--dry-run"),
                ..Request::default()
            };
            rest.end()?;
            engine::install(system, request, &say).map(code)
        }
        "uninstall" => {
            let (also, is_dry_run) = uninstall_request(&mut rest)?;
            engine::uninstall(system, also, is_dry_run, &say).map(code)
        }
        "wizard" => {
            let release = running_release();
            rest.end()?;
            wizard::run(system, release).map(|()| ExitCode::SUCCESS)
        }
        "addon" => addon(system, &mut rest),
        "move-data" => {
            let to = PathBuf::from(rest.option("--to")?.context("--to is missing: there is no default")?);
            let from = rest
                .option("--from")?
                .map_or_else(|| fetch::installed(&**system).map(|s| s.root), |from| Ok(from.into()))?;
            let is_real = rest.flag("--copy");
            let given = account_only(&mut rest)?;
            let record = crate::record::Record::open(&system.state_dir())?;
            let settings = Settings::resolve(&given, &record, &system.facts())?.0;
            if system.is_administrator() {
                // Before anything is made.
                system.check_account(&settings)?;
            }
            // Run by the player, what is copied is the player's already.
            let give = |folder: &Path| {
                if system.is_administrator() { system.give_to_player(&settings, folder) } else { Ok(()) }
            };
            move_data(&from, &to, is_real, &give, &say).map(|()| ExitCode::SUCCESS)
        }
        "update" => {
            let request = fetch::Request { is_forced: rest.flag("--force"), ..fetch::Request::default() };
            rest.end()?;
            fetch::update(&**system, &request, &say_update).map(|_| ExitCode::SUCCESS)
        }
        "apply" => {
            let archive = PathBuf::from(rest.next()?);
            rest.end()?;
            apply::apply(&**system, &archive, &apply::Pace::default(), &say_update)
                .map(|()| ExitCode::SUCCESS)
        }
        "rollback" => {
            rest.end()?;
            apply::roll_back(&**system, &apply::Pace::default(), &say_update).map(|()| ExitCode::SUCCESS)
        }
        "guard" => {
            rest.end()?;
            guard::guard(&**system).map(|()| ExitCode::SUCCESS)
        }
        "refresh" => {
            let root = match rest.option("--root")? {
                Some(root) => root.into(),
                None => fetch::installed(&**system)?.root,
            };
            rest.end()?;
            system.refresh(&root).map(|()| ExitCode::SUCCESS)
        }
        "check-password" => {
            rest.end()?;
            let player = system.facts().player.context("nobody is signed in")?;
            Ok(match system.check_logon_password(&player, &secret(LOGON_PASSWORD).unwrap_or_default()) {
                Some(true) => ExitCode::SUCCESS,
                Some(false) => ExitCode::from(2),
                None => ExitCode::from(3),
            })
        }
        unknown => {
            eprintln!("gamecore-setup: no command named {unknown}\n\n{HELP}");
            Ok(ExitCode::from(2))
        }
    }
}

fn code(outcome: Outcome) -> ExitCode {
    ExitCode::from(outcome as u8)
}

fn uninstall_request(rest: &mut Arguments) -> Result<(Also, bool)> {
    let also = Also {
        emulators: rest.flag("--remove-emulators"),
        packages: rest.flag("--remove-packages"),
        user: rest.flag("--remove-user"),
    };
    let is_dry_run = rest.flag("--dry-run");
    rest.end()?;
    Ok((also, is_dry_run))
}

fn install_request(rest: &mut Arguments) -> Result<Request> {
    let mut given = match rest.option("--conf")? {
        Some(file) => conf::read(Path::new(&file))?,
        None => conf::Values::new(),
    };
    let only = rest.option("--only")?.map(|names| names.split(',').map(str::to_owned).collect());
    let is_dry_run = rest.flag("--dry-run");
    given.extend(key_values(rest)?);
    Ok(Request {
        given,
        web_password: secret(WEB_PASSWORD),
        logon_password: secret(LOGON_PASSWORD),
        release: running_release(),
        only: only.unwrap_or_default(),
        is_dry_run,
        starts_later: None,
    })
}

/// What is left on the command line: settings, as in the file of `--conf`.
fn key_values(rest: &mut Arguments) -> Result<conf::Values> {
    let mut given = conf::Values::new();
    for argument in std::mem::take(&mut rest.0) {
        let Some((key, value)) = argument.split_once('=') else { bail!("'{argument}' is not KEY=value") };
        if SECRETS.contains(&key) {
            bail!(
                "{key} on a command line is seen by every account of this PC: write it in a file for --conf"
            );
        }
        given.insert(key.to_owned(), value.to_owned());
    }
    Ok(given)
}

/// `move-data` uses no other setting: one given to it would be dropped without a word.
fn account_only(rest: &mut Arguments) -> Result<conf::Values> {
    let given = key_values(rest)?;
    if let Some(key) = given.keys().find(|key| *key != "USER_NAME") {
        bail!("move-data takes USER_NAME=<account> and no other setting, not {key}");
    }
    Ok(given)
}

/// Absent is not empty: an account may have no password.
fn secret(variable: &str) -> Option<Secret> {
    env::var(variable).ok().map(Secret::new)
}

/// The unpacked release this program came in. `None`: it is the installed one, or it came alone.
fn running_release() -> Option<PathBuf> {
    let program = env::current_exe().ok()?;
    let folder = program.parent()?.parent()?;
    let is_release = folder.join(VERSION).is_file() && folder.join(MANIFEST).is_file();
    let record = crate::record::Record::open(&system::real().state_dir()).ok();
    let installed = record.as_ref().and_then(|record| record.setting("CodeRoot")).map(Path::new);
    let is_installed = installed.is_some_and(|root| root.canonicalize().ok() == folder.canonicalize().ok());
    (is_release && !is_installed).then(|| folder.to_owned())
}

fn say(said: Said) {
    let is_watched = env::var("GAMECORE_PROGRESS").is_ok_and(|value| value == "1");
    let line = match said {
        Said::Progress { percent, label } if is_watched => format!("{PROGRESS} {percent} {label}"),
        Said::Progress { percent, label } => format!("[{percent:>3} %] {label}"),
        Said::Line(text) => format!("   {text}"),
        Said::Warning(text) => format!("   WARNING: {text}"),
    };
    // Whoever reads this may have closed the window: that is no reason to stop half way.
    let _ = writeln!(std::io::stdout(), "{line}");
}

fn say_update(said: Said) {
    if let Said::Line(text) | Said::Warning(text) = said {
        let _ = writeln!(std::io::stdout(), "[update] {text}");
    }
}

fn addon(system: &Arc<dyn SystemSetup>, rest: &mut Arguments) -> Result<ExitCode> {
    // The answer of `list` is on the standard output, and nothing else.
    let verb = rest.next()?;
    let is_list = verb == "list";
    let say = move |said: Said| match said {
        Said::Line(text) if !is_list => {
            let _ = writeln!(std::io::stdout(), "[gamecore-addon] {text}");
        }
        Said::Warning(text) => eprintln!("[gamecore-addon] WARNING: {text}"),
        Said::Line(text) => eprintln!("[gamecore-addon] {text}"),
        Said::Progress { .. } => {}
    };
    if verb == "auth-reset" {
        rest.end()?;
        return auth_reset(system);
    }
    let addons = Addons::open(&**system, &say)?;
    match verb.as_str() {
        "install" => addons.install(&rest.last()?)?,
        "remove" => addons.remove(&rest.last()?)?,
        "update" => addons.update(&std::mem::take(&mut rest.0))?,
        "list" => {
            let is_json = rest.flag("--json");
            rest.end()?;
            let found = addons.list();
            let _ = if is_json {
                writeln!(std::io::stdout(), "{}", serde_json::to_string_pretty(&found)?)
            } else {
                write!(std::io::stdout(), "{}", crate::addons::as_text(&found))
            };
        }
        other => bail!("no command named {other}: install, remove, update, list or auth-reset"),
    }
    Ok(ExitCode::SUCCESS)
}

/// The server's own command: it asks on the terminal, hashes, and ends every session. In the player's
/// account, or the server could not read what it wrote.
fn auth_reset(system: &Arc<dyn SystemSetup>) -> Result<ExitCode> {
    let settings = fetch::installed(&**system)?;
    let mut command = command(&settings.root.join(release::program(system.facts().os, "gamecore")))?;
    command.arg("auth-reset").env("GAMECORE_PATH", &settings.root).env("GAMECORE_DATA", &settings.data);
    if let Some(password) = secret(WEB_PASSWORD) {
        command.env(PASSWORD_VARIABLE, password.reveal());
    }
    let status = system.as_player(&settings, command).status()?;
    Ok(if status.success() { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}

/// What is left of the command line.
struct Arguments(Vec<String>);

impl Arguments {
    fn flag(&mut self, name: &str) -> bool {
        let before = self.0.len();
        self.0.retain(|argument| argument != name);
        self.0.len() != before
    }

    fn option(&mut self, name: &str) -> Result<Option<String>> {
        let Some(at) = self.0.iter().position(|argument| argument == name) else { return Ok(None) };
        self.0.remove(at);
        if at >= self.0.len() {
            bail!("{name} needs a value");
        }
        Ok(Some(self.0.remove(at)))
    }

    fn next(&mut self) -> Result<String> {
        if self.0.is_empty() {
            bail!("something is missing. See: gamecore-setup help");
        }
        Ok(self.0.remove(0))
    }

    fn last(&mut self) -> Result<String> {
        let last = self.next()?;
        self.end()?;
        Ok(last)
    }

    fn end(&self) -> Result<()> {
        match self.0.first() {
            Some(extra) => bail!("'{extra}' is not expected here. See: gamecore-setup help"),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::fake::FakeSystem;

    fn arguments(text: &str) -> Arguments {
        Arguments(text.split_whitespace().map(str::to_owned).collect())
    }

    // spec 11 R19
    #[test]
    fn a_password_on_the_command_line_is_refused() {
        for key in SECRETS {
            let refused = install_request(&mut arguments(&format!("{key}=x"))).unwrap_err();
            assert!(refused.to_string().contains("--conf"), "{key}");
        }
    }

    /// Root on a PC that has no GameCore any more: nothing else says who plays.
    #[test]
    fn move_data_takes_the_account_and_no_word_nobody_expects() {
        let given = account_only(&mut arguments("USER_NAME=sam")).unwrap();
        assert_eq!(given["USER_NAME"], "sam");
        for wrong in ["--cpoy", "USERNAME=sam", "GAMECORE_DATA=/x", "WEB_PASSWORD=x"] {
            assert!(account_only(&mut arguments(wrong)).is_err(), "{wrong}");
        }
    }

    /// An empty folder of root's stayed, and the right run after it left the new folder to root.
    #[test]
    fn move_data_for_an_account_that_does_not_exist_makes_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let (from, to) = (folder.path().join("GameCore"), folder.path().join("moved"));
        fs::create_dir_all(from.join("emu/nes")).unwrap();
        let fake = Arc::new(FakeSystem::new(folder.path(), platform::Os::Linux));
        fake.behave(|pc| (pc.is_administrator, pc.missing_account) = (true, Some("smo".to_owned())));
        let system: Arc<dyn SystemSetup> = fake.clone();
        let run = |player: &str| {
            let line = format!("--from {} --to {} --copy USER_NAME={player}", from.display(), to.display());
            dispatch(&system, "move-data", &arguments(&line).0)
        };
        assert!(run("smo").unwrap_err().to_string().contains("smo"));
        assert!(!to.exists());
        let _ = run("sam").unwrap();
        assert!(fake.asked().contains(&format!("give {}", to.display())));
    }

    // spec 11 R18
    #[test]
    fn the_command_line_wins_over_the_file() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("install.conf");
        fs::write(&file, "WEB_PORT=9000\nMODE=minimal\n").unwrap();
        let line = format!("--conf {} --dry-run --only a,b WEB_PORT=9001", file.display());
        let request = install_request(&mut arguments(&line)).unwrap();
        assert_eq!((request.given["WEB_PORT"].as_str(), request.given["MODE"].as_str()), ("9001", "minimal"));
        assert!(request.is_dry_run && request.only == ["a", "b"]);
    }

    #[test]
    fn an_uninstall_takes_more_only_when_it_is_asked() {
        assert_eq!(uninstall_request(&mut arguments("")).unwrap(), (Also::default(), false));
        let asked = uninstall_request(&mut arguments("--remove-user --dry-run --remove-emulators")).unwrap();
        assert_eq!(asked, (Also { emulators: true, packages: false, user: true }, true));
        // Of the Python edition for Linux: it deleted the games.
        assert!(uninstall_request(&mut arguments("--purge")).is_err());
    }

    #[test]
    fn a_word_nobody_expects_stops_the_command() {
        assert!(install_request(&mut arguments("--unatended")).is_err());
        assert!(arguments("rom-manager extra").last().is_err());
        assert!(arguments("--conf").option("--conf").is_err());
    }
}
