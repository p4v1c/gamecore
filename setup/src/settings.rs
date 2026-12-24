//! What an install is told, checked before anything is written. Spec 11 §1.2, §1.12, §3.1.
//!
//! The choices of the last install, `install.conf` over them, the command line over both. The two passwords
//! never come from a command line and are never kept.

mod paths;

use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use platform::Os;
use serde_json::{Map, Value};

pub use paths::{data_root_of_a_new_install, is_inside};

use crate::{conf::Values, record::Record, secret::Secret};

const DEFAULT_PORT: &str = "8765";
const DEFAULT_LAN_PORT: &str = "8443";

/// A key of `install.conf`, and its name in the install record when it is kept there.
struct Key {
    name: &'static str,
    kept: Option<&'static str>,
}

const fn kept(name: &'static str, kept: &'static str) -> Key {
    Key { name, kept: Some(kept) }
}

const fn told_once(name: &'static str) -> Key {
    Key { name, kept: None }
}

/// Every key, on both systems. The names of the record are those of the Windows edition in Python.
const KEYS: [Key; 26] = [
    kept("USER_NAME", "ConsoleUser"),
    kept("GAMECORE_PATH", "CodeRoot"),
    kept("GAMECORE_DATA", "DataRoot"),
    kept("WEB_PORT", "Port"),
    kept("LAN_PORT", "WebPort"),
    kept("CONSOLE_MODE", "ConsoleMode"),
    kept("AUTOLOGON", "Autologon"),
    kept("SSH", "Ssh"),
    kept("KIOSK", "Kiosk"),
    kept("QUIET_BOOT", "QuietBoot"),
    kept("DEFENDER_OFF", "DefenderOff"),
    kept("TRUST_NETWORK", "TrustNetwork"),
    kept("MODE", "Mode"),
    kept("EMULATORS", "EMULATORS"),
    kept("APPS", "APPS"),
    kept("ADDONS", "ADDONS"),
    kept("MEDIA_INDEX", "MEDIA_INDEX"),
    told_once("BIOS_SOURCE"),
    told_once("WEB_PASSWORD"),
    told_once("TGDB_API_KEY"),
    told_once("SS_DEV_ID"),
    told_once("SS_DEV_PASSWORD"),
    told_once("SS_USER"),
    told_once("SS_PASSWORD"),
    // Accepted and unused: this edition ships no pack that asks for them.
    told_once("TWITCH_CLIENT_ID"),
    told_once("TWITCH_CLIENT_SECRET"),
];

/// Key of `install.conf`, variable the server reads.
const SCRAPER_KEYS: [(&str, &str); 5] = [
    ("TGDB_API_KEY", "THEGAMESDB_API_KEY"),
    ("SS_DEV_ID", "SCREENSCRAPER_DEV_ID"),
    ("SS_DEV_PASSWORD", "SCREENSCRAPER_DEV_PASSWORD"),
    ("SS_USER", "SCREENSCRAPER_USER"),
    ("SS_PASSWORD", "SCREENSCRAPER_PASSWORD"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// The PC signs in by itself and starts into GameCore.
    Console,
    /// A program somebody opens and closes.
    Application,
}

/// Packs or addons.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    All,
    /// Empty: none.
    These(Vec<String>),
}

impl Choice {
    pub fn is_none(&self) -> bool {
        matches!(self, Self::These(ids) if ids.is_empty())
    }

    fn parse(key: &str, text: &str) -> Result<Self> {
        let ids: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
        match ids.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
            ["all"] => return Ok(Self::All),
            ["none"] => return Ok(Self::These(vec![])),
            _ => {}
        }
        match ids.iter().find(|id| !is_id(id)) {
            Some(id) => bail!("{key} holds '{id}', which is not the id of a pack or an addon"),
            None => Ok(Self::These(ids)),
        }
    }

    pub fn text(&self) -> String {
        match self {
            Self::All => "all".to_owned(),
            Self::These(ids) if ids.is_empty() => "none".to_owned(),
            Self::These(ids) => ids.join(" "),
        }
    }
}

/// `[a-z0-9][a-z0-9._-]*`. These names end in commands and in paths.
pub fn is_id(text: &str) -> bool {
    let is_plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    text.bytes().next().is_some_and(is_plain)
        && text.bytes().all(|byte| is_plain(byte) || b"._-".contains(&byte))
}

/// What this PC proposes. Asked of the system once, so that the rules below are the same for a test.
#[derive(Debug, Clone)]
pub struct Facts {
    pub os: Os,
    /// Who sits at the PC. On Windows not the administrator who answered the question of UAC.
    pub player: Option<String>,
    /// For a PC without GameCore.
    pub root: PathBuf,
    pub data: PathBuf,
}

#[derive(Debug, Clone)]
pub struct Settings {
    pub player: String,
    pub root: PathBuf,
    pub data: PathBuf,
    pub port: u16,
    /// Of Caddy, for the home network.
    pub lan_port: u16,
    pub mode: Mode,
    /// GameCore alone: no emulator, no application.
    pub is_minimal: bool,
    pub emulators: Choice,
    pub apps: Choice,
    pub addons: Choice,
    pub signs_in: bool,
    pub ssh: bool,
    pub kiosk: bool,
    pub quiet_boot: bool,
    pub defender_off: bool,
    /// `None`: nobody said, and the network is left as it is.
    pub trusts_network: Option<bool>,
    pub media_index: bool,
    pub bios_source: Option<PathBuf>,
    /// Name of the server's variable, key. Only those given: the others keep the value they have.
    pub scraper_keys: Vec<(&'static str, Secret)>,
    /// `None` keeps the one there is.
    pub web_password: Option<Secret>,
    /// Typed for this run: it replaces the one there is. That of `install.conf` is for a first install.
    pub web_password_is_new: bool,
    /// Of the player's account. An empty one is an answer too: an account without a password.
    pub logon_password: Option<Secret>,
}

impl Settings {
    /// `given`: `install.conf` with the command line over it. Also gives what is to be said about it.
    pub fn resolve(given: &Values, record: &Record, facts: &Facts) -> Result<(Self, Vec<String>)> {
        let mut warnings = Vec::new();
        for (key, value) in given {
            if !KEYS.iter().any(|known| known.name == key) {
                warnings.push(format!("{key} is not a setting of this installer: is it a typing mistake?"));
            } else if key.starts_with("TWITCH_") && !value.is_empty() {
                warnings.push(format!("{key} is not used: this edition has no Twitch tile yet"));
            }
            if value.contains(char::is_control) {
                bail!("{key} holds a line break or another character nobody can type");
            }
        }
        let resolver = Resolver { given, record, os: facts.os };
        Ok((resolver.settings(facts)?, warnings))
    }

    /// Those of the last install, for an uninstall or an update. `None` without one.
    pub fn installed(record: &Record, facts: &Facts) -> Result<Option<Self>> {
        if record.setting("CodeRoot").is_none() {
            return Ok(None);
        }
        Ok(Some(Resolver { given: &Values::new(), record, os: facts.os }.settings(facts)?))
    }

    /// The answers this PC would give, by their name in `install.conf`: what the wizard shows first.
    pub fn proposed(&self) -> Values {
        let kept = self.to_keep();
        let value = |key: &Key| Some((key.name.to_owned(), kept.get(key.kept?)?.as_str()?.to_owned()));
        KEYS.iter().filter_map(value).collect()
    }

    /// Whether the web page has a password already.
    pub fn has_web_password(&self) -> bool {
        self.data.join("config/auth.json").is_file()
    }

    /// What the record keeps, written as `install.conf` writes it. Never a password nor a key.
    pub fn to_keep(&self) -> Map<String, Value> {
        let bit = |is_on: bool| if is_on { "1" } else { "0" }.to_owned();
        let path = |path: &Path| path.to_string_lossy().into_owned();
        let mut values = vec![
            ("ConsoleUser", self.player.clone()),
            ("CodeRoot", path(&self.root)),
            ("DataRoot", path(&self.data)),
            ("Port", self.port.to_string()),
            ("WebPort", self.lan_port.to_string()),
            ("ConsoleMode", bit(self.mode == Mode::Console)),
            ("Mode", if self.is_minimal { "minimal" } else { "full" }.to_owned()),
            ("Autologon", bit(self.signs_in)),
            ("Ssh", bit(self.ssh)),
            ("Kiosk", bit(self.kiosk)),
            ("QuietBoot", bit(self.quiet_boot)),
            ("DefenderOff", bit(self.defender_off)),
            ("EMULATORS", self.emulators.text()),
            ("APPS", self.apps.text()),
            ("ADDONS", self.addons.text()),
            ("MEDIA_INDEX", bit(self.media_index)),
        ];
        if let Some(trusts) = self.trusts_network {
            values.push(("TrustNetwork", bit(trusts)));
        }
        values.into_iter().map(|(name, value)| (name.to_owned(), value.into())).collect()
    }
}

struct Resolver<'a> {
    given: &'a Values,
    record: &'a Record,
    os: Os,
}

impl Resolver<'_> {
    /// An empty value is an answer for a list, and nothing said for the others.
    fn raw(&self, key: &str) -> Option<&str> {
        let kept = || self.record.setting(KEYS.iter().find(|known| known.name == key)?.kept?);
        self.given.get(key).map(String::as_str).or_else(kept)
    }

    fn text(&self, key: &str) -> Option<&str> {
        self.raw(key).filter(|value| !value.is_empty())
    }

    fn bit(&self, key: &str, default: bool) -> Result<bool> {
        match self.text(key) {
            None => Ok(default),
            Some("1") => Ok(true),
            Some("0") => Ok(false),
            Some(other) => bail!("{key} must be 1 or 0, not '{other}'"),
        }
    }

    fn port(&self, key: &str, default: &str) -> Result<u16> {
        let text = self.text(key).unwrap_or(default);
        match text.parse() {
            Ok(port) if port > 0 && text.bytes().all(|byte| byte.is_ascii_digit()) => Ok(port),
            _ => bail!("{key} must be a port number from 1 to 65535, not '{text}'"),
        }
    }

    fn choice(&self, key: &str, default: &str) -> Result<Choice> {
        Choice::parse(key, self.raw(key).unwrap_or(default))
    }

    fn settings(&self, facts: &Facts) -> Result<Settings> {
        let is_minimal = match self.text("MODE").unwrap_or("full") {
            "full" => false,
            "minimal" => true,
            other => bail!("MODE must be full or minimal, not '{other}'"),
        };
        let packs = |key| if is_minimal { Ok(Choice::These(vec![])) } else { self.choice(key, "all") };
        let (root, data) = self.roots(facts)?;
        let (port, lan_port) =
            (self.port("WEB_PORT", DEFAULT_PORT)?, self.port("LAN_PORT", DEFAULT_LAN_PORT)?);
        if port == lan_port {
            bail!("WEB_PORT and LAN_PORT are both {port}: two programs cannot share a port");
        }
        let scraper_keys = SCRAPER_KEYS.into_iter();
        Ok(Settings {
            player: self.player(facts)?,
            root,
            data,
            port,
            lan_port,
            // A PC installed before the setting existed is a console.
            mode: if self.bit("CONSOLE_MODE", true)? { Mode::Console } else { Mode::Application },
            is_minimal,
            emulators: packs("EMULATORS")?,
            apps: packs("APPS")?,
            addons: self.choice("ADDONS", "rom-manager")?,
            signs_in: self.bit("AUTOLOGON", true)?,
            ssh: self.bit("SSH", true)?,
            kiosk: self.bit("KIOSK", true)?,
            quiet_boot: self.bit("QUIET_BOOT", true)?,
            defender_off: self.bit("DEFENDER_OFF", true)?,
            trusts_network: match self.text("TRUST_NETWORK") {
                None => None,
                Some(_) => Some(self.bit("TRUST_NETWORK", false)?),
            },
            media_index: self.bit("MEDIA_INDEX", true)?,
            bios_source: match self.text("BIOS_SOURCE") {
                None => None,
                Some(text) => Some(paths::parse(self.os, "BIOS_SOURCE", text)?),
            },
            scraper_keys: scraper_keys
                .filter_map(|(key, variable)| Some((variable, Secret::new(self.text(key)?))))
                .collect(),
            web_password: self.text("WEB_PASSWORD").map(Secret::new),
            web_password_is_new: false,
            logon_password: None,
        })
    }

    fn player(&self, facts: &Facts) -> Result<String> {
        let Some(name) = self.text("USER_NAME").or(facts.player.as_deref()) else {
            bail!("USER_NAME is missing: the account GameCore runs in")
        };
        let mut letters = name.bytes();
        let is_good = match self.os {
            Os::Linux => {
                letters.next().is_some_and(|first| first.is_ascii_lowercase() || first == b'_')
                    && letters.all(|byte| {
                        byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"_-".contains(&byte)
                    })
            }
            // Of the characters Windows refuses in a name, those that would leave a command line or a path.
            Os::Windows => {
                !name.contains(['"', '/', '[', ']', ':', ';', '|', '=', ',', '+', '*', '?', '<', '>'])
            }
        };
        if !is_good {
            bail!("USER_NAME '{name}' is not the name of an account");
        }
        Ok(name.to_owned())
    }

    fn roots(&self, facts: &Facts) -> Result<(PathBuf, PathBuf)> {
        // One of the last install was checked then.
        let folder = |key: &str| match self.given.get(key).filter(|text| !text.is_empty()) {
            Some(typed) => paths::parse_root(self.os, key, typed).map(Some),
            None => Ok(self.text(key).map(PathBuf::from)),
        };
        let root = folder("GAMECORE_PATH")?.unwrap_or_else(|| facts.root.clone());
        let data = folder("GAMECORE_DATA")?.unwrap_or_else(|| facts.data.clone());
        let installed = |name| self.record.setting(name).map(PathBuf::from);
        if let Some(present) = installed("CodeRoot")
            && !paths::is_same(self.os, &present, &root)
            && present.join("VERSION").is_file()
        {
            // The services, the tasks and the shortcuts name it.
            bail!(
                "GameCore is installed in {}: uninstall it first to put it in {}. Your games stay",
                present.display(),
                root.display()
            );
        }
        // Old Linux installs have both in one folder, and an update knows how to leave the player's files alone.
        let is_as_before =
            installed("DataRoot").is_some_and(|present| paths::is_same(self.os, &present, &data));
        if is_inside(self.os, &data, &root) && !is_as_before {
            bail!(
                "the data folder {} is inside the program folder {root}, which an update replaces: choose another folder. Games that are already there are copied with: gamecore-setup move-data --from {root} --to <folder> --copy",
                data.display(),
                root = root.display()
            );
        }
        if is_inside(self.os, &root, &data) && !paths::is_same(self.os, &root, &data) {
            bail!(
                "the program folder {} is inside the data folder {}, which the player may write: choose another folder",
                root.display(),
                data.display()
            );
        }
        Ok((root, data))
    }
}

#[cfg(test)]
mod tests;
