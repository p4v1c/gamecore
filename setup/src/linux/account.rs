//! The player's account: found, made when it is missing, and lent to what must not run as root.

use std::{path::PathBuf, process::Command};

use anyhow::{Result, bail};
use rustix::process::geteuid;

use super::{former, pc::Pc};
use crate::{
    record::Record,
    settings::{Mode, Settings},
    system::{Also, Said, Say, Step},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub name: String,
    pub uid: u32,
    pub gid: u32,
    pub home: PathBuf,
}

/// A line of `/etc/passwd`, or of `getent passwd`.
fn parse(line: &str) -> Option<Account> {
    let mut parts = line.trim_end().split(':');
    let name = parts.next()?.to_owned();
    let (uid, gid) = (parts.nth(1)?.parse().ok()?, parts.next()?.parse().ok()?);
    Some(Account { name, uid, gid, home: PathBuf::from(parts.nth(1)?) })
}

/// By its name or its number. `None`: there is none.
pub fn find(pc: &Pc, who: &str) -> Result<Option<Account>> {
    let answer = pc.ask("getent", &["passwd", "--", who])?;
    match answer.code {
        Some(0) => Ok(answer.stdout.lines().next().and_then(parse)),
        Some(2) => Ok(None),
        _ => bail!("the accounts of this PC cannot be read: {}", answer.complaint()),
    }
}

pub fn of(pc: &Pc, settings: &Settings) -> Result<Account> {
    match find(pc, &settings.player)? {
        Some(account) => Ok(account),
        None => bail!("this PC has no account named {}", settings.player),
    }
}

/// The unit that runs the services of this account. The system starts it when the player signs in.
pub fn services(account: &Account) -> String {
    format!("user@{}.service", account.uid)
}

/// The same command in this account, with its own variables and none of ours. Root hands nothing else over.
pub fn lent_to(account: &Account, command: Command) -> Command {
    if !geteuid().is_root() {
        return command;
    }
    let runtime = format!("/run/user/{}", account.uid);
    let mut lent = Command::new("/usr/bin/runuser");
    lent.args(["-u", &account.name, "--"]).arg(command.get_program()).args(command.get_args());
    lent.env_clear()
        .env("PATH", "/usr/local/bin:/usr/bin")
        .env("LANG", std::env::var_os("LANG").unwrap_or_else(|| "C.UTF-8".into()))
        .env("HOME", &account.home)
        .env("USER", &account.name)
        .env("LOGNAME", &account.name)
        .env("DBUS_SESSION_BUS_ADDRESS", format!("unix:path={runtime}/bus"))
        .env("XDG_RUNTIME_DIR", runtime);
    for (name, value) in command.get_envs() {
        match value {
            Some(value) => lent.env(name, value),
            None => lent.env_remove(name),
        };
    }
    // Not the folder of root: the program could not even look at it.
    lent.current_dir(command.get_current_dir().unwrap_or(std::path::Path::new("/")));
    lent
}

/// The account itself. Only a console gets a new one: an application lives in somebody's desktop.
pub struct PlayerAccount(pub Pc);

const CREATED: &str = "created";

impl Step for PlayerAccount {
    fn name(&self) -> &'static str {
        "account"
    }

    fn label(&self) -> &'static str {
        "Account of the player"
    }

    fn is_recorded(&self, record: &Record) -> bool {
        record.step(self.name()).is_some_and(|noted| noted.contains_key(CREATED))
            || former::is_set(record, "USER_CREATED")
    }

    fn goes(&self, also: Also) -> bool {
        also.user
    }

    fn check(&self, settings: &Settings) -> Result<()> {
        let player = &settings.player;
        if player == "root" {
            bail!("GameCore does not run as root: choose the account of a player");
        }
        if settings.mode == Mode::Console {
            return Ok(());
        }
        if find(&self.0, player)?.is_none() {
            bail!(
                "without console mode, USER_NAME is the account whose desktop opens GameCore, and this PC has no account named {player}"
            );
        }
        // The account GameCore makes has no password: only the automatic sign-in opened it.
        let state = self.0.ask("passwd", &["-S", player])?.stdout;
        if state.split_whitespace().nth(1) == Some("L") {
            bail!(
                "{player} has no password, and without console mode this PC does not sign in by itself. Give it one first: sudo passwd {player}"
            );
        }
        Ok(())
    }

    fn plan(&self, settings: &Settings, _record: &Record) -> Result<Vec<String>> {
        let is_there = find(&self.0, &settings.player)?.is_some();
        Ok(if is_there { vec![] } else { vec![format!("create the account {}", settings.player)] })
    }

    fn apply(&self, settings: &Settings, record: &mut Record, _say: Say) -> Result<()> {
        if find(&self.0, &settings.player)?.is_some() {
            return Ok(());
        }
        record.note(self.name(), CREATED, settings.player.as_str())?;
        self.0
            .must("useradd", &["--create-home", "--user-group", "--shell", "/bin/bash", &settings.player])?;
        Ok(())
    }

    /// Its folder stays: it holds the saves of the emulators.
    fn undo(&self, record: &Record, say: Say) -> Result<()> {
        let noted = record.step(self.name()).and_then(|noted| noted.get(CREATED)?.as_str());
        let Some(player) = noted.or(record.setting("ConsoleUser")) else { return Ok(()) };
        let Some(account) = find(&self.0, player)? else { return Ok(()) };
        if account.uid < 1000 {
            bail!("{player} is an account of the system");
        }
        // They may run without anybody signed in, and an account that runs something is not deleted.
        self.0.ask("systemctl", &["stop", &services(&account)])?;
        self.0.must("userdel", &["--", player])?;
        say(Said::Line(format!("{} stays: it may hold saves", account.home.display())));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux::testing::{install, pc, settings, settings_with};

    const PLAYER: &str = "player:x:1000:1001:The Player:/home/player:/bin/bash";

    #[test]
    fn an_account_is_read_as_getent_writes_it() {
        let account = parse(PLAYER).unwrap();
        assert_eq!((account.uid, account.gid, account.home), (1000, 1001, "/home/player".into()));
        assert_eq!(parse("player:x:"), None);
    }

    #[test]
    fn a_missing_account_is_made_noted_and_only_taken_away_when_asked() {
        let (folder, pc, fake) = pc();
        let mut record = Record::open(folder.path()).unwrap();
        let (step, settings) = (PlayerAccount(pc.clone()), settings(folder.path()));
        assert_eq!(step.plan(&settings, &record).unwrap(), ["create the account player"]);
        step.apply(&settings, &mut record, &crate::linux::testing::quiet).unwrap();
        assert!(
            fake.asked().iter().any(|line| line.starts_with("/usr/bin/useradd") && line.ends_with("player"))
        );
        assert!(step.is_recorded(&record) && !step.goes(Also::default()));

        fake.behave(|pc| pc.answers.push(("getent".into(), PLAYER.into())));
        assert_eq!(install(&step, &settings, &mut record), Vec::<String>::new());
        fake.asked();
        step.undo(&record, &crate::linux::testing::quiet).unwrap();
        // Never with --remove: the saves of the emulators are there.
        let asked = fake.asked();
        // Its services may run with nobody signed in, and `userdel` refuses an account that runs something.
        let last = ["/usr/bin/systemctl stop user@1000.service", "/usr/bin/userdel -- player"];
        assert_eq!(asked[asked.len() - 2..], last);
    }

    #[test]
    fn an_account_that_was_there_is_not_ours() {
        let (folder, pc, fake) = pc();
        fake.behave(|pc| pc.answers.push(("getent".into(), PLAYER.into())));
        let mut record = Record::open(folder.path()).unwrap();
        let step = PlayerAccount(pc);
        install(&step, &settings(folder.path()), &mut record);
        assert!(!step.is_recorded(&record));
    }

    // spec 11 R78
    #[test]
    fn an_application_needs_an_account_that_can_sign_in() {
        let (folder, pc, fake) = pc();
        let settings = settings_with(folder.path(), &[("CONSOLE_MODE", "0")]);
        let step = PlayerAccount(pc);
        assert!(step.check(&settings).unwrap_err().to_string().contains("no account named player"));
        fake.behave(|pc| {
            pc.answers.push(("getent".into(), PLAYER.into()));
            pc.answers.push(("passwd -S".into(), "player L 2026-12-24 0 99999 7 -1".into()));
        });
        assert!(step.check(&settings).unwrap_err().to_string().contains("sudo passwd player"));
        fake.behave(|pc| pc.answers.last_mut().unwrap().1 = "player P 2026-12-24 0 99999 7 -1".into());
        step.check(&settings).unwrap();
    }
}
