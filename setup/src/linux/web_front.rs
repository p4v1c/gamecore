//! Caddy, the only door of the home network: its settings, and the certificate this PC trusts.

use std::{thread, time::Duration};

use anyhow::Result;

use super::{
    file_steps::text,
    former,
    pc::{Pc, fill},
    written::{Wanted, remove, write},
};
use crate::{
    record::Record,
    settings::{Mode, Settings},
    system::{Said, Say, Step},
    update::plan,
};

const CADDYFILE: &str = "/etc/caddy/Caddyfile";
const ENVIRONMENT: &str = "/etc/systemd/system/caddy.service.d/gamecore.conf";
const ADMIN: &str = "unix//run/caddy/admin.socket";
const AUTHORITY: &str = "/var/lib/caddy/pki";

/// Whether the settings Caddy reads are those of GameCore. The other ones are of a site of the owner.
pub fn is_ours(pc: &Pc) -> bool {
    pc.text(CADDYFILE).is_ok_and(|text| text.is_some_and(|text| text.contains("GameCore")))
}

/// Somebody has a site of their own here. The file as its package brings it is nobody's.
fn is_of_the_owner(pc: &Pc) -> Result<bool> {
    if pc.text(CADDYFILE)?.is_none() || is_ours(pc) {
        return Ok(false);
    }
    let check = pc.ask("pacman", &["-Qkk", "--", "caddy"])?;
    Ok(format!("{}{}", check.stdout, check.stderr).contains(CADDYFILE))
}

fn files(settings: &Settings) -> Result<[Wanted; 2]> {
    Ok([
        Wanted::new(CADDYFILE, include_str!("../../../install/Caddyfile")),
        Wanted::new(ENVIRONMENT, fill(text!("caddy.conf"), settings)?),
    ])
}

/// The page where a phone sends games.
pub struct WebFront(pub Pc);

/// In the record: what was there is a site of the owner, not the page every package of Caddy brings.
const IS_A_SITE: &str = "is-a-site";
const FORMER_SITE: &str = "CADDYFILE_BACKUP";

impl WebFront {
    /// On somebody's desktop their site stays, and there is no page.
    fn is_declined(&self, settings: &Settings) -> Result<bool> {
        Ok(settings.mode == Mode::Application && is_of_the_owner(&self.0)?)
    }

    /// The one a console put aside.
    fn site(&self, record: &Record) -> Result<Option<String>> {
        let noted = record.step(self.name());
        if noted.is_some_and(|noted| noted.contains_key(IS_A_SITE)) {
            return Ok(noted.and_then(|noted| noted.get(CADDYFILE)?.as_str()).map(str::to_owned));
        }
        former::backup(&self.0, record, FORMER_SITE)
    }

    /// The same, on a PC that is no console any more. A file somebody changed since stays.
    fn site_to_put_back(&self, settings: &Settings, record: &Record) -> Result<Option<String>> {
        if settings.mode == Mode::Application && is_ours(&self.0) { self.site(record) } else { Ok(None) }
    }

    fn delete_backup(&self, record: &Record) -> Result<()> {
        match former::value(record, FORMER_SITE) {
            Some(backup) => remove(&self.0.file(backup)).map(drop),
            None => Ok(()),
        }
    }

    fn reload(&self) -> Result<()> {
        self.0.must("systemctl", &["daemon-reload"])?;
        // Not started where it is off: an application starts it when it opens.
        self.0.must("systemctl", &["try-restart", "--no-block", "caddy.service"]).map(drop)
    }
}

impl Step for WebFront {
    fn name(&self) -> &'static str {
        "web-front"
    }

    fn label(&self) -> &'static str {
        "Web page"
    }

    fn is_core(&self) -> bool {
        false
    }

    fn is_recorded(&self, record: &Record) -> bool {
        record.step(self.name()).is_some() || former::value(record, "CADDY_WAS_ACTIVE").is_some()
    }

    fn plan(&self, settings: &Settings, record: &Record) -> Result<Vec<String>> {
        if self.site_to_put_back(settings, record)?.is_some() {
            return Ok(vec![format!(
                "put your own {CADDYFILE} back: there is no web page of GameCore beside it"
            )]);
        }
        if self.is_declined(settings)? {
            return Ok(vec![]);
        }
        let mut plan = self.0.differing(&files(settings)?);
        if is_of_the_owner(&self.0)? {
            plan.push(format!("keep your own {CADDYFILE} in the install record: uninstalling puts it back"));
        }
        Ok(plan)
    }

    fn apply(&self, settings: &Settings, record: &mut Record, _say: Say) -> Result<()> {
        if let Some(site) = self.site_to_put_back(settings, record)? {
            self.0.put_back(self.name(), record)?;
            write(&self.0.file(CADDYFILE), site.as_bytes(), 0o644)?;
            self.delete_backup(record)?;
            record.forget_step(self.name())?;
            return self.reload();
        }
        // Ours is there already: what was before it is in the notes of the edition before.
        if is_ours(&self.0) {
            let before = former::backup(&self.0, record, FORMER_SITE)?;
            if before.is_some() {
                record.note(self.name(), IS_A_SITE, true)?;
            }
            record.note(self.name(), CADDYFILE, before)?;
        } else if is_of_the_owner(&self.0)? {
            // Also one that was written over our page since: the last one is what comes back.
            record.write(self.name(), IS_A_SITE, true.into())?;
            record.write(self.name(), CADDYFILE, self.0.text(CADDYFILE)?.into())?;
        }
        self.0.write_all(self.name(), record, &files(settings)?)?;
        self.reload()
    }

    fn undo(&self, record: &Record, say: Say) -> Result<()> {
        self.0.put_back(self.name(), record)?;
        if is_ours(&self.0) {
            // Of the edition before, with this one never installed over it.
            match former::backup(&self.0, record, FORMER_SITE)? {
                Some(text) => write(&self.0.file(CADDYFILE), text.as_bytes(), 0o644)?,
                None => drop(remove(&self.0.file(CADDYFILE))?),
            }
        }
        self.delete_backup(record)?;
        self.reload()?;
        if self.0.text(CADDYFILE)?.is_none() && self.0.has("caddy") {
            say(Said::Line("Caddy has no settings any more: sudo pacman -S caddy brings its own".to_owned()));
        }
        // The key every phone of the house was told to trust. That of a site of the owner is not ours.
        if !self.0.is_on_at_start("caddy.service") && !is_of_the_owner(&self.0)? {
            plan::remove(&self.0.file(AUTHORITY))?;
        }
        Ok(())
    }
}

/// The browser of the TV opens the pages of the addons without a warning.
pub struct Trust(pub Pc);

const ANCHORS: &str = "/etc/ca-certificates/trust-source/anchors";

pub fn is_trusted(pc: &Pc) -> bool {
    let mut names = std::fs::read_dir(pc.file(ANCHORS)).into_iter().flatten().flatten();
    names.any(|entry| entry.file_name().as_encoded_bytes().starts_with(b"Caddy_Local_Authority"))
}

impl Step for Trust {
    fn name(&self) -> &'static str {
        "web-certificate"
    }

    fn label(&self) -> &'static str {
        "Certificate of the web page"
    }

    fn is_core(&self) -> bool {
        false
    }

    fn is_console_only(&self) -> bool {
        true
    }

    fn is_recorded(&self, record: &Record) -> bool {
        record.step(self.name()).is_some()
            || (former::was_there(record)
                && (former::value(record, former::WAS_CONSOLE).is_some()
                    || record.setting("ConsoleMode") == Some("1"))
                && is_trusted(&self.0))
    }

    fn plan(&self, _settings: &Settings, _record: &Record) -> Result<Vec<String>> {
        let line = "trust the certificate Caddy makes for this PC, on this PC".to_owned();
        Ok(if is_trusted(&self.0) { vec![] } else { vec![line] })
    }

    fn apply(&self, _settings: &Settings, record: &mut Record, _say: Say) -> Result<()> {
        record.note(self.name(), "trusted", true)?;
        let trust = || self.0.must("caddy", &["trust", "--address", ADMIN]);
        let mut done = trust();
        // It makes its authority at its first start.
        for _ in 0..15 {
            if done.is_ok() {
                break;
            }
            if self.0.runs("caddy.service") {
                thread::sleep(Duration::from_secs(1));
            }
            done = trust();
        }
        done.map(drop)
    }

    fn undo(&self, _record: &Record, _say: Say) -> Result<()> {
        let root = "/var/lib/caddy/pki/authorities/local/root.crt";
        // Its certificate is enough: the service may be off already.
        if self.0.file(root).is_file() {
            self.0.ask("caddy", &["untrust", "--cert", root])?;
        }
        if is_trusted(&self.0) {
            for entry in std::fs::read_dir(self.0.file(ANCHORS))?.flatten() {
                if entry.file_name().as_encoded_bytes().starts_with(b"Caddy_Local_Authority") {
                    remove(&entry.path())?;
                }
            }
            self.0.must("update-ca-trust", &[])?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::linux::testing::{install, pc, quiet, settings, settings_with};

    fn put(pc: &Pc, path: &str, text: &str) {
        write(&pc.file(path), text.as_bytes(), 0o644).unwrap();
    }

    // spec 11 R2
    #[test]
    fn a_site_of_the_owner_comes_back_from_a_console_and_is_not_touched_by_an_application() {
        let (folder, pc, fake) = pc();
        put(&pc, CADDYFILE, "my.site\n");
        fake.behave(|pc| {
            pc.answers.push(("-Qkk".into(), format!("warning: caddy: {CADDYFILE} (Size mismatch)")));
        });
        let mut record = Record::open(folder.path()).unwrap();
        let step = WebFront(pc.clone());
        let application = settings_with(folder.path(), &[("CONSOLE_MODE", "0")]);
        assert!(step.plan(&application, &record).unwrap().is_empty());
        let console = settings(folder.path());
        assert_eq!(step.plan(&console, &record).unwrap().len(), 3);
        step.apply(&console, &mut record, &quiet).unwrap();
        assert!(is_ours(&pc));
        put(&pc, CADDYFILE, "my.newer.site\n");
        step.apply(&console, &mut record, &quiet).unwrap();
        step.undo(&record, &quiet).unwrap();
        assert_eq!(pc.text(CADDYFILE).unwrap().unwrap(), "my.newer.site\n");
        assert!(!pc.file(ENVIRONMENT).exists());
    }

    // spec 11 R1, R2
    #[test]
    fn the_site_the_edition_before_put_aside_comes_back_too() {
        for installs_first in [true, false] {
            let (folder, pc, _) = pc();
            let backup = "/etc/caddy/Caddyfile.pre-gamecore";
            let manifest = format!("USER_NAME=player\nCADDY_WAS_ACTIVE=active\nCADDYFILE_BACKUP={backup}\n");
            fs::write(folder.path().join("manifest.env"), manifest).unwrap();
            put(&pc, CADDYFILE, "# GameCore of before\n");
            put(&pc, backup, "my.site\n");
            let mut record = Record::open(folder.path()).unwrap();
            let step = WebFront(pc.clone());
            assert!(step.is_recorded(&record));
            if installs_first {
                install(&step, &settings(folder.path()), &mut record);
            }
            step.undo(&record, &quiet).unwrap();
            assert_eq!(pc.text(CADDYFILE).unwrap().unwrap(), "my.site\n", "{installs_first}");
            assert!(!pc.file(backup).exists());
        }
    }

    // spec 11 R33
    #[test]
    fn only_the_account_of_caddy_reaches_what_changes_its_settings() {
        // Its service makes this folder, for itself alone.
        let folder = "/run/caddy/";
        assert!(ADMIN.strip_prefix("unix/").is_some_and(|path| path.starts_with(folder)));
        assert!(text!("caddy.conf").contains(&format!("GAMECORE_CADDY_ADMIN={ADMIN}\n")));
        assert!(include_str!("../../../install/Caddyfile").contains("admin {$GAMECORE_CADDY_ADMIN:"));
    }

    #[test]
    fn the_authority_goes_unless_the_owner_uses_it() {
        for (is_on, is_kept) in [(false, false), (true, true)] {
            let (folder, pc, fake) = pc();
            put(&pc, "/var/lib/caddy/pki/authorities/local/root.key", "key");
            if !is_on {
                fake.behave(|pc| pc.failing.push("is-enabled".into()));
            }
            let mut record = Record::open(folder.path()).unwrap();
            install(&WebFront(pc.clone()), &settings(folder.path()), &mut record);
            WebFront(pc.clone()).undo(&record, &quiet).unwrap();
            assert_eq!(pc.file(AUTHORITY).exists(), is_kept);
        }
    }

    #[test]
    fn the_certificate_is_asked_for_until_caddy_has_made_it() {
        let (folder, pc, fake) = pc();
        let mut record = Record::open(folder.path()).unwrap();
        fake.behave(|pc| pc.failing.extend(["caddy trust".into(), "is-active".into()]));
        assert!(Trust(pc.clone()).apply(&settings(folder.path()), &mut record, &quiet).is_err());
        assert_eq!(fake.asked().iter().filter(|line| line.contains("caddy trust")).count(), 16);
        put(&pc, &format!("{ANCHORS}/Caddy_Local_Authority_1.crt"), "x");
        fake.behave(|pc| pc.failing.clear());
        assert!(Trust(pc.clone()).plan(&settings(folder.path()), &record).unwrap().is_empty());
        Trust(pc.clone()).undo(&record, &quiet).unwrap();
        assert!(!is_trusted(&pc));
    }
}
