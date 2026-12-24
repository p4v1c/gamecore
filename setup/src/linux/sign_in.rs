//! What makes a PC start into GameCore instead of its desktop. The last step: without everything before it the
//! PC would start into nothing.

use std::fs;

use anyhow::{Result, bail};
use serde_json::Value;

use super::{
    former,
    pc::Pc,
    session::{
        autologin,
        select::{How, Select},
    },
    written::{remove, write},
};
use crate::{
    record::Record,
    settings::Settings,
    system::{Said, Say, Step},
};

const LINK: &str = "/etc/systemd/system/display-manager.service";
const TARGET: &str = "/etc/systemd/system/default.target";
const KDE: &str = "/etc/sddm.conf.d/kde_settings.conf";
/// Read after all the others, and never ours to replace.
const MAIN: &str = "/etc/sddm.conf";
const REARM: &str = "gamecore-rearm-console.service";
const SERVER: &str = "gamecore-backend.service";
/// The first text of each file of SDDM that lost its automatic sign-in.
const SIGN_IN: &str = "sign-in-of ";

pub struct SignIn(pub Pc);

impl SignIn {
    /// Where a link of systemd leads: the name of a unit.
    fn led_to(&self, link: &str) -> Option<String> {
        let target = fs::read_link(self.0.file(link)).ok()?;
        Some(target.file_name()?.to_str()?.to_owned())
    }

    /// Files of the desktop that also say who signs in, and into what.
    fn rivals(&self) -> Result<Vec<(&'static str, String, String)>> {
        let mut rivals = Vec::new();
        for path in [KDE, MAIN] {
            if let Some(text) = self.0.text(path)?
                && let Some(without) = autologin::without(&text)
            {
                rivals.push((path, text, without));
            }
        }
        Ok(rivals)
    }

    fn select(&self, settings: &Settings) -> Select {
        Select {
            pc: self.0.clone(),
            state: self.0.system.state_dir(),
            player: Some(settings.player.clone()),
            asks_who_plays: !settings.signs_in,
        }
    }

    /// A trip to the desktop is going on: the next start is GameCore's anyway.
    fn is_away(&self) -> bool {
        self.0.system.state_dir().join("rearm-console").exists()
    }

    fn is_chosen(&self, settings: &Settings) -> bool {
        if !settings.signs_in {
            return !self.0.file(autologin::OURS).exists();
        }
        let chosen = autologin::chosen(&self.0);
        chosen.session == "gamecore" && chosen.user == settings.player
    }

    /// Units that must be on at every start, and are not.
    fn off(&self) -> Vec<&'static str> {
        [SERVER, REARM].into_iter().filter(|unit| !self.0.is_on_at_start(unit)).collect()
    }
}

impl Step for SignIn {
    fn name(&self) -> &'static str {
        "sign-in"
    }

    fn label(&self) -> &'static str {
        "Starting into GameCore"
    }

    fn is_console_only(&self) -> bool {
        true
    }

    fn replaces_the_desktop(&self) -> bool {
        true
    }

    fn is_recorded(&self, record: &Record) -> bool {
        // The edition before noted nothing for a console that signed in by itself. The mode in the record is the
        // new one already when the PC becomes an application: its file is what says so.
        record.step(self.name()).is_some()
            || (former::was_there(record)
                && (record.setting("ConsoleMode") != Some("0") || self.0.file(autologin::OURS).exists()))
    }

    fn plan(&self, settings: &Settings, _record: &Record) -> Result<Vec<String>> {
        let mut plan: Vec<_> = self.off().iter().map(|unit| format!("start {unit} with the PC")).collect();
        if self.led_to(LINK).as_deref() != Some("sddm.service") {
            plan.push("let SDDM show the first screen".to_owned());
        }
        if self.led_to(TARGET).as_deref() != Some("graphical.target") {
            plan.push("start this PC with a screen (graphical.target)".to_owned());
        }
        for (path, ..) in self.rivals()? {
            plan.push(format!("take the automatic sign-in out of {path}"));
        }
        if !self.is_chosen(settings) && !self.is_away() {
            plan.push(if settings.signs_in {
                format!("sign {} in by itself, into GameCore", settings.player)
            } else {
                "ask who plays at every start".to_owned()
            });
        }
        Ok(plan)
    }

    fn apply(&self, settings: &Settings, record: &mut Record, say: Say) -> Result<()> {
        self.0.must("systemctl", &["enable", SERVER, REARM])?;
        for (link, unit) in [(LINK, "sddm.service"), (TARGET, "graphical.target")] {
            let before = self.led_to(link);
            if before.as_deref() == Some(unit) {
                continue;
            }
            record.note(self.name(), &format!("link {link}"), before)?;
            match link {
                LINK => self.0.must("systemctl", &["enable", "--force", unit])?,
                _ => self.0.must("systemctl", &["set-default", unit])?,
            };
        }
        let select = self.select(settings);
        // While the desktop's own file still says which session was there.
        if !self.is_away() {
            select.remember()?;
        }
        for (path, text, without) in self.rivals()? {
            // The edition before took it out already, and KDE wrote another one since: the first one counts.
            let first = if path == KDE { self.former_kde(record)? } else { None };
            record.note(self.name(), &format!("{SIGN_IN}{path}"), first.unwrap_or(text))?;
            write(&self.0.file(path), without.as_bytes(), 0o644)?;
        }
        if !settings.signs_in {
            remove(&self.0.file(autologin::OURS))?;
        }
        if self.is_away() {
            return Ok(());
        }
        select.arm(How::default(), &mut |line| say(Said::Line(line)))
    }

    fn undo(&self, record: &Record, say: Say) -> Result<()> {
        let noted = record.step(self.name());
        for path in [KDE, MAIN] {
            let kept =
                noted.and_then(|noted| noted.get(&format!("{SIGN_IN}{path}"))?.as_str().map(str::to_owned));
            let kept = match kept {
                None if path == KDE => self.former_kde(record)?,
                kept => kept,
            };
            if let Some(text) = kept {
                write(&self.0.file(path), text.as_bytes(), 0o644)?;
            }
        }
        // Refused where it is off already, or gone.
        self.0.ask("systemctl", &["disable", SERVER, REARM])?;
        for link in [LINK, TARGET] {
            let Some(before) = noted.and_then(|noted| noted.get(&format!("link {link}"))) else { continue };
            self.put_link_back(link, before)?;
        }
        // Last: without it, nothing tells that the edition before had made a console.
        remove(&self.0.file(autologin::OURS))?;
        if let Some(backup) = former::value(record, "KDE_SDDM_BACKUP") {
            remove(&self.0.file(backup))?;
        }
        let state = self.0.system.state_dir();
        for name in ["previous-session", "rearm-console", "autologin.pre-session", KDE_BACKUP] {
            remove(&state.join(name))?;
        }
        crate::update::plan::remove(&state.join("retired-sddm"))?;
        say(Said::Line("restart the PC: its first screen is read once, when it starts".to_owned()));
        Ok(())
    }
}

const KDE_BACKUP: &str = "kde_settings.conf.pre-gamecore";

impl SignIn {
    /// The desktop's file as it was before the edition before.
    fn former_kde(&self, record: &Record) -> Result<Option<String>> {
        if let Some(text) = former::backup(&self.0, record, "KDE_SDDM_BACKUP")? {
            return Ok(Some(text));
        }
        Ok(fs::read_to_string(self.0.system.state_dir().join(KDE_BACKUP)).ok())
    }

    /// `before`: the unit it led to; null: there was no link.
    fn put_link_back(&self, link: &str, before: &Value) -> Result<()> {
        let Some(unit) = before.as_str() else {
            return remove(&self.0.file(link)).map(drop);
        };
        let is_name = |byte: u8| byte.is_ascii_alphanumeric() || b"-_.@".contains(&byte);
        if !unit.bytes().all(is_name) || unit.starts_with('-') {
            bail!("the install record names '{unit}', which is no unit");
        }
        // Uninstalled since: the one that is there stays.
        if !self.0.ask("systemctl", &["cat", unit])?.is_success() {
            return Ok(());
        }
        match link {
            LINK => self.0.must("systemctl", &["enable", "--force", unit])?,
            _ => self.0.must("systemctl", &["set-default", unit])?,
        };
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;
    use crate::linux::{
        session::autologin::tests::put,
        testing::{pc, quiet, settings, settings_with},
    };

    fn desktop(pc: &Pc) {
        put(pc, "/usr/bin/kwin_x11", "");
        put(pc, "/usr/share/xsessions/gamecore.desktop", "");
        put(pc, "/usr/share/wayland-sessions/plasma.desktop", "");
        put(pc, KDE, "[Autologin]\nUser=owner\nSession=plasma\n\n[Theme]\nCurrent=breeze\n");
        fs::create_dir_all(pc.file("/etc/systemd/system")).unwrap();
        symlink("/usr/lib/systemd/system/gdm.service", pc.file(LINK)).unwrap();
        fs::create_dir_all(pc.system.state_dir()).unwrap();
    }

    // spec 11 R48, R50
    #[test]
    fn the_pc_starts_into_gamecore_and_an_uninstall_gives_its_desktop_back() {
        let (folder, pc, fake) = pc();
        desktop(&pc);
        let kde = pc.text(KDE).unwrap().unwrap();
        let (step, settings) = (SignIn(pc.clone()), settings(folder.path()));
        let mut record = Record::open(folder.path()).unwrap();
        assert!(step.plan(&settings, &record).unwrap().len() >= 4);
        step.apply(&settings, &mut record, &quiet).unwrap();
        let chosen = autologin::chosen(&pc);
        assert_eq!((chosen.session.as_str(), chosen.user.as_str()), ("gamecore", "player"));
        assert_eq!(pc.text(KDE).unwrap().unwrap(), "[Autologin]\n\n[Theme]\nCurrent=breeze\n");
        assert_eq!(fs::read_to_string(pc.system.state_dir().join("previous-session")).unwrap(), "plasma\n");
        // The links are those of the fake PC: `systemctl` made none.
        assert_eq!(step.plan(&settings, &record).unwrap().len(), 2);
        // KDE writes its file again.
        put(&pc, KDE, "[Autologin]\nUser=owner\nSession=other\n");
        step.apply(&settings, &mut record, &quiet).unwrap();
        fake.asked();
        step.undo(&record, &quiet).unwrap();
        assert_eq!(pc.text(KDE).unwrap().unwrap(), kde);
        assert_eq!(autologin::chosen(&pc).session, "plasma");
        let asked = fake.asked();
        assert!(asked.iter().any(|line| line.ends_with("enable --force gdm.service")));
        assert!(asked.iter().any(|line| line.ends_with(&format!("disable {SERVER} {REARM}"))));
        assert_eq!(fs::read_dir(pc.system.state_dir()).unwrap().count(), 0);
    }

    #[test]
    fn an_owner_who_wants_a_password_is_asked_for_it() {
        let (folder, pc, _) = pc();
        desktop(&pc);
        let mut record = Record::open(folder.path()).unwrap();
        let step = SignIn(pc.clone());
        step.apply(&settings(folder.path()), &mut record, &quiet).unwrap();
        let asking = settings_with(folder.path(), &[("AUTOLOGON", "0")]);
        assert!(step.plan(&asking, &record).unwrap().contains(&"ask who plays at every start".to_owned()));
        step.apply(&asking, &mut record, &quiet).unwrap();
        assert_eq!(autologin::chosen(&pc).user, "");
        assert!(!step.plan(&asking, &record).unwrap().iter().any(|line| line.contains("who plays")));
    }

    // spec 11 R56
    #[test]
    fn a_repair_from_the_desktop_does_not_end_the_trip() {
        let (folder, pc, _) = pc();
        desktop(&pc);
        let mut record = Record::open(folder.path()).unwrap();
        let (step, settings) = (SignIn(pc.clone()), settings(folder.path()));
        step.apply(&settings, &mut record, &quiet).unwrap();
        let away = How { once: true, ..How::default() };
        step.select(&settings).leave(away, &mut |_| {}).unwrap();
        step.apply(&settings, &mut record, &quiet).unwrap();
        assert_eq!(autologin::chosen(&pc).session, "plasma");
        assert!(step.is_away());
    }

    // spec 11 R1
    #[test]
    fn the_sign_in_the_edition_before_took_out_comes_back() {
        let (folder, pc, _) = pc();
        desktop(&pc);
        let backup = "/var/lib/gamecore/kde_settings.conf.pre-gamecore";
        let manifest = format!("USER_NAME=player\nCONSOLE_MODE=1\nKDE_SDDM_BACKUP={backup}\n");
        fs::write(folder.path().join("manifest.env"), manifest).unwrap();
        put(&pc, backup, "[Autologin]\nSession=first\n");
        put(&pc, KDE, "[Theme]\nCurrent=breeze\n");
        let record = Record::open(folder.path()).unwrap();
        let step = SignIn(pc.clone());
        assert!(step.is_recorded(&record));
        step.undo(&record, &quiet).unwrap();
        assert_eq!(autologin::chosen(&pc).session, "first");
    }
}
