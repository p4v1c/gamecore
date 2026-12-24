//! What this PC opens when it starts: GameCore, or the desktop it had. Spec 11 §1.7.

use std::{fs, path::PathBuf};

use anyhow::{Result, bail};

use super::{
    super::{
        account,
        pc::Pc,
        written::{remove, write},
    },
    autologin,
};
use crate::update::last::now;

const X11: &str = "/usr/share/xsessions";
const WAYLAND: &str = "/usr/share/wayland-sessions";
const GAMECORE: &str = "gamecore";
pub const USAGE: &str = "usage: gamecore-session-select status
       gamecore-session-select gamecore [--force] [--restart-dm]
       gamecore-session-select desktop [--once] [--restart-dm]";

/// The desktops people choose, when nobody noted which one was there.
const PREFERRED: [&str; 16] = [
    "plasmax11",
    "plasma",
    "plasma-x11",
    "gnome-xorg",
    "gnome",
    "xfce",
    "mate",
    "cinnamon",
    "lxqt",
    "lxde",
    "budgie",
    "deepin",
    "pantheon",
    "i3",
    "sway",
    "hyprland",
];
/// Those a console can put its windows with, the best first. Spec 11 R49.
pub const WINDOW_MANAGERS: [&str; 3] = ["kwin_x11", "kwin", "openbox"];

pub struct Select {
    pub pc: Pc,
    pub state: PathBuf,
    /// Who the PC signs in. Known by the installer; read from what SDDM does otherwise.
    pub player: Option<String>,
    /// `AUTOLOGON=0`.
    pub asks_who_plays: bool,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct How {
    /// Also without a window manager.
    pub force: bool,
    /// Until the next start of the PC.
    pub once: bool,
    pub restart: bool,
}

impl Select {
    /// The command typed by a person, or by GameCore through sudo.
    pub fn obey(&self, words: &[String]) -> Result<()> {
        let Some((verb, options)) = words.split_first() else { bail!("{USAGE}") };
        let mut how = How::default();
        for option in options {
            match (verb.as_str(), option.as_str()) {
                (GAMECORE, "--force") => how.force = true,
                ("desktop", "--once") => how.once = true,
                (GAMECORE | "desktop", "--restart-dm") => how.restart = true,
                _ => bail!("unknown option: {option}\n{USAGE}"),
            }
        }
        match verb.as_str() {
            "status" => {
                print!("{}", self.status());
                return Ok(());
            }
            GAMECORE => self.arm(how, &mut |line| println!("{line}"))?,
            "desktop" => self.leave(how, &mut |line| println!("{line}"))?,
            _ => bail!("{USAGE}"),
        }
        if how.restart { self.restart_display_manager() } else { Ok(()) }
    }

    fn status(&self) -> String {
        let chosen = autologin::chosen(&self.pc);
        let mut text = String::new();
        for path in &chosen.unreadable {
            text.push_str(&format!("{path} cannot be read by this account: with sudo the answer is sure\n"));
        }
        let mode =
            if chosen.session == GAMECORE { "GameCore, with no desktop behind it" } else { "the desktop" };
        let session = if chosen.session.is_empty() { "nothing by itself" } else { &chosen.session };
        let entry = if self.is_there(GAMECORE) { "there" } else { "missing: GameCore is not a console here" };
        text.push_str(&format!(
            "this PC opens     {mode}\nautomatic sign-in {session}\nGameCore session  {entry}\n"
        ));
        let names: Vec<_> = self.desktops().into_iter().map(|(name, _)| name).collect();
        text.push_str(&format!("desktops          {}\n", names.join(" ")));
        text
    }

    fn is_there(&self, session: &str) -> bool {
        [X11, WAYLAND].iter().any(|folder| self.pc.file(&format!("{folder}/{session}.desktop")).is_file())
    }

    /// Their names, and whether they are of X11. GameCore is none: it would be the way back to itself.
    fn desktops(&self) -> Vec<(String, bool)> {
        let mut found = Vec::new();
        for (folder, is_x11) in [(X11, true), (WAYLAND, false)] {
            let entries = fs::read_dir(self.pc.file(folder)).into_iter().flatten().flatten();
            let mut names: Vec<_> = entries
                .filter_map(|entry| entry.file_name().to_str()?.strip_suffix(".desktop").map(str::to_owned))
                .filter(|name| name != GAMECORE)
                .collect();
            names.sort();
            found.extend(names.into_iter().map(|name| (name, is_x11)));
        }
        found
    }

    // spec 11 R50, R51: that of the player, else a known one, else any, and openbox when there is no other.
    fn desktop(&self) -> Option<String> {
        let there = self.desktops();
        let is_there = |name: &str| there.iter().any(|(known, _)| known == name);
        let noted = fs::read_to_string(self.state.join("previous-session")).unwrap_or_default();
        if is_there(noted.trim()) {
            return Some(noted.trim().to_owned());
        }
        for only_x11 in [true, false] {
            let of_kind =
                || there.iter().filter(|(name, is_x11)| (*is_x11 || !only_x11) && name != "openbox");
            let preferred = PREFERRED.iter().find(|name| of_kind().any(|(known, _)| known == *name));
            let any = || of_kind().next().map(|(name, _)| name.clone());
            if let Some(found) = preferred.map(|name| (*name).to_owned()).or_else(any) {
                return Some(found);
            }
        }
        there.into_iter().next().map(|(name, _)| name)
    }

    fn player(&self) -> Result<String> {
        if let Some(player) = &self.player {
            return Ok(player.clone());
        }
        let user = autologin::chosen(&self.pc).user;
        if user.is_empty() || user == "root" {
            bail!("nobody knows which account this PC signs in: run gamecore-setup install");
        }
        match account::find(&self.pc, &user)? {
            Some(account) => Ok(account.name),
            None => bail!("this PC has no account named {user}"),
        }
    }

    /// The desktop this PC opens now, to come back to it. Guessed later, it would be another one.
    pub fn remember(&self) -> Result<()> {
        let session = autologin::chosen(&self.pc).session;
        let is_a_desktop = session != "openbox" || self.desktops().iter().all(|(name, _)| name == "openbox");
        if [GAMECORE, ""].contains(&session.as_str()) || !is_a_desktop {
            return Ok(());
        }
        write(&self.state.join("previous-session"), format!("{session}\n").as_bytes(), 0o644)
    }

    /// The next sign-in opens GameCore.
    pub fn arm(&self, how: How, say: &mut dyn FnMut(String)) -> Result<()> {
        if !self.is_there(GAMECORE) {
            bail!("GameCore is not a console on this PC: sudo gamecore-setup install CONSOLE_MODE=1");
        }
        if !how.force && !WINDOW_MANAGERS.iter().any(|name| self.pc.has(name)) {
            bail!(
                "this PC has nothing to place the windows of GameCore: sudo pacman -S kwin-x11, or openbox"
            );
        }
        self.remember()?;
        self.choose(GAMECORE, say)?;
        // A trip that was going on is over.
        remove(&self.marker())?;
        say("From the next sign-in this PC opens GameCore.".to_owned());
        Ok(())
    }

    /// The next sign-in opens the desktop.
    pub fn leave(&self, how: How, say: &mut dyn FnMut(String)) -> Result<()> {
        let Some(desktop) = self.desktop() else {
            bail!("no desktop is installed: this PC would have nothing to show without GameCore");
        };
        self.choose(&desktop, say)?;
        if how.once {
            write(&self.marker(), now().as_bytes(), 0o644)?;
            say(format!("The desktop ({desktop}) until this PC restarts, then GameCore again."));
        } else {
            remove(&self.marker())?;
            say(format!("From the next sign-in this PC opens the desktop ({desktop})."));
        }
        Ok(())
    }

    /// `gamecore-rearm-console.service` looks for it at the next start.
    fn marker(&self) -> PathBuf {
        self.state.join("rearm-console")
    }

    // spec 11 R53
    fn choose(&self, session: &str, say: &mut dyn FnMut(String)) -> Result<()> {
        // Nobody is signed in by itself: the player picks the session, and it asks for the password.
        if self.asks_who_plays {
            return Ok(());
        }
        let player = self.player()?;
        for name in autologin::retire_ours(&self.pc, &self.state.join("retired-sddm"))? {
            say(format!("{name}, of an earlier GameCore, was put aside"));
        }
        autologin::choose(&self.pc, session, &player)?;
        let chosen = autologin::chosen(&self.pc);
        if (chosen.session.as_str(), &chosen.user) != (session, &player) {
            bail!(
                "SDDM will open '{}' for '{}' and not '{session}': {} decides, because it is read last. Move it away, then try again.",
                chosen.session,
                chosen.user,
                chosen.by
            );
        }
        Ok(())
    }

    /// It reads its settings once, when it starts. This ends the session on the screen.
    fn restart_display_manager(&self) -> Result<()> {
        for unit in ["display-manager.service", "sddm.service"] {
            if self.pc.ask("systemctl", &["cat", unit])?.is_success() {
                return self.pc.must("systemctl", &["restart", "--no-block", unit]).map(drop);
            }
        }
        bail!("this PC has no display manager: sign out for the change")
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tempfile::TempDir;

    use super::{super::autologin::tests::put, *};
    use crate::{fake::FakeSystem, linux::testing};

    /// Plasma of X11 and of Wayland, openbox, GameCore and KWin.
    fn console() -> (TempDir, Select, Arc<FakeSystem>) {
        let (folder, pc, fake) = testing::pc();
        for name in ["plasmax11", "openbox", "gamecore"] {
            put(&pc, &format!("{X11}/{name}.desktop"), "");
        }
        put(&pc, &format!("{WAYLAND}/plasma.desktop"), "");
        put(&pc, "/usr/bin/kwin_x11", "");
        put(&pc, "/etc/sddm.conf.d/kde_settings.conf", "[Autologin]\nUser=player\nSession=plasma\n");
        let state = folder.path().join("state");
        (folder, Select { pc, state, player: None, asks_who_plays: false }, fake)
    }

    fn obey(select: &Select, words: &str) -> Result<()> {
        select.obey(&words.split_whitespace().map(str::to_owned).collect::<Vec<_>>())
    }

    fn session(select: &Select) -> String {
        autologin::chosen(&select.pc).session
    }

    fn known(select: Select) -> Select {
        Select { player: Some("player".to_owned()), ..select }
    }

    // spec 11 R50, R51, R56
    #[test]
    fn the_desktop_that_was_there_comes_back() {
        let (_folder, select, _) = console();
        let select = known(select);
        obey(&select, "gamecore").unwrap();
        assert_eq!(session(&select), "gamecore");
        // A second time, and GameCore is not noted as the desktop.
        obey(&select, "gamecore").unwrap();
        obey(&select, "desktop --once").unwrap();
        assert_eq!(session(&select), "plasma");
        assert!(select.marker().exists());
        obey(&select, "gamecore --force").unwrap();
        assert!(!select.marker().exists());
        obey(&select, "desktop --once").unwrap();
        obey(&select, "desktop").unwrap();
        assert!(!select.marker().exists());
        // It was uninstalled since: another one, of X11 first.
        fs::remove_file(select.pc.file(&format!("{WAYLAND}/plasma.desktop"))).unwrap();
        obey(&select, "desktop").unwrap();
        assert_eq!(session(&select), "plasmax11");
    }

    // spec 11 R50, R51
    #[test]
    fn openbox_is_a_desktop_only_when_there_is_no_other_and_nothing_strands_the_player() {
        let (_folder, select, _) = console();
        let select = known(select);
        for path in ["/etc/sddm.conf.d/kde_settings.conf", "/usr/share/xsessions/plasmax11.desktop"] {
            fs::remove_file(select.pc.file(path)).unwrap();
        }
        assert_eq!(select.desktop().unwrap(), "plasma");
        fs::remove_file(select.pc.file(&format!("{WAYLAND}/plasma.desktop"))).unwrap();
        assert_eq!(select.desktop().unwrap(), "openbox");
        obey(&select, "gamecore").unwrap();
        fs::remove_file(select.pc.file(&format!("{X11}/openbox.desktop"))).unwrap();
        assert!(obey(&select, "desktop --once --restart-dm").is_err());
        assert_eq!(session(&select), "gamecore");
        assert!(!select.marker().exists());
    }

    // spec 11 R49
    #[test]
    fn a_console_that_could_show_nothing_is_not_chosen() {
        let (_folder, select, _) = console();
        let select = known(select);
        fs::remove_file(select.pc.file("/usr/bin/kwin_x11")).unwrap();
        assert!(obey(&select, "gamecore").unwrap_err().to_string().contains("kwin-x11"));
        obey(&select, "gamecore --force").unwrap();
        obey(&select, "desktop").unwrap();
        put(&select.pc, "/usr/bin/openbox", "");
        obey(&select, "gamecore").unwrap();
        fs::remove_file(select.pc.file(&format!("{X11}/gamecore.desktop"))).unwrap();
        assert!(obey(&select, "gamecore --force").is_err());
    }

    // spec 11 R53
    #[test]
    fn a_file_that_wins_is_named_and_the_screen_stays_on() {
        let (_folder, select, fake) = console();
        let select = known(select);
        put(&select.pc, "/etc/sddm.conf.d/zzz-mine.conf", "[Autologin]\nSession=plasmax11\n");
        let refused = obey(&select, "gamecore --restart-dm").unwrap_err().to_string();
        assert!(refused.contains("/etc/sddm.conf.d/zzz-mine.conf decides"), "{refused}");
        assert!(!fake.asked().iter().any(|line| line.contains("restart")));
        put(&select.pc, "/etc/sddm.conf.d/zzz-mine.conf", "[Theme]\n");
        obey(&select, "gamecore --restart-dm").unwrap();
        assert_eq!(
            fake.asked().last().unwrap(),
            "/usr/bin/systemctl restart --no-block display-manager.service"
        );
    }

    #[test]
    fn a_word_nobody_expects_changes_nothing() {
        let (_folder, select, _) = console();
        for words in ["", "x", "gamecore --once", "desktop --force", "status --restart-dm", "gamecore ../x"] {
            assert!(obey(&select, words).is_err(), "{words}");
        }
        assert_eq!(session(&select), "plasma");
        assert!(
            select.status().contains("the desktop\n") && select.status().contains("openbox plasmax11 plasma")
        );
    }
}
