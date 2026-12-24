//! `session.env`: what `gamecore-session` hands the server and the interface. It holds the keys of the player's
//! accounts, so administrators alone may read it.

use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use platform::files;

use crate::{
    environment::plain_line,
    record::Record,
    settings::{Mode, Settings},
    system::{Say, Step},
    windows::{state_dir, win32::rights},
};

/// Nothing comes from the folder above, where everybody may read.
const ADMINISTRATORS_ONLY: &str = "D:PAI(A;;FA;;;SY)(A;;FA;;;BA)";
/// Of an account of the player, kept when nobody gives a new one.
const KEYS: [&str; 5] = [
    "THEGAMESDB_API_KEY",
    "SCREENSCRAPER_DEV_ID",
    "SCREENSCRAPER_DEV_PASSWORD",
    "SCREENSCRAPER_USER",
    "SCREENSCRAPER_PASSWORD",
];

pub type Values = BTreeMap<String, String>;

pub fn path(state: &Path) -> PathBuf {
    state.join("session.env")
}

/// `NAME=value`, the value to the letter. An editor may have put a mark at the start.
pub fn parse(text: &str) -> Values {
    let lines = text.strip_prefix('\u{feff}').unwrap_or(text).lines().map(str::trim);
    lines
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .map(|(name, value)| (name.trim().to_owned(), value.trim().to_owned()))
        .collect()
}

pub fn read(state: &Path) -> Result<Values> {
    let path = path(state);
    let text = fs::read_to_string(&path).with_context(|| path.display().to_string())?;
    Ok(parse(&text))
}

fn text(settings: &Settings, present: &Values) -> Result<String> {
    let folder = |path: &Path| path.to_string_lossy().into_owned();
    let mut values = vec![
        ("GAMECORE_PATH", folder(&settings.root)),
        ("GAMECORE_DATA", folder(&settings.data)),
        ("GAMECORE_BACKEND_PORT", settings.port.to_string()),
        ("GAMECORE_LAN_PORT", settings.lan_port.to_string()),
    ];
    if settings.mode == Mode::Application {
        values.push(("GAMECORE_CONSOLE_MODE", "0".to_owned()));
    }
    // A Wi-Fi joined later from the settings gets the same answer.
    if settings.trusts_network == Some(true) {
        values.push(("GAMECORE_TRUST_NETWORK", "1".to_owned()));
    }
    // The server makes the index by itself when it is missing.
    if !settings.media_index {
        values.push(("GAMECORE_MEDIA_INDEX", "0".to_owned()));
    }
    for name in KEYS {
        let given =
            settings.scraper_keys.iter().find(|(key, _)| *key == name).map(|(_, value)| value.reveal());
        let value = given.or_else(|| present.get(name).map(String::as_str)).unwrap_or_default();
        if !value.is_empty() {
            values.push((name, value.to_owned()));
        }
    }
    let mut text = String::from(
        "# Written by gamecore-setup, read by gamecore-session.\n# Administrators only: it holds the keys of your accounts.\n",
    );
    for (name, value) in values {
        text += &plain_line(name, &value)?;
        text.push('\n');
    }
    Ok(text)
}

pub struct SessionEnv;

impl SessionEnv {
    /// `None`: the file is as it should be.
    fn wanted(settings: &Settings) -> Result<Option<String>> {
        let state = state_dir();
        let present = match fs::read_to_string(path(&state)) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
            present => super::unless_refused(
                present.with_context(|| path(&state).display().to_string()),
                String::new(),
            )?,
        };
        let wanted = text(settings, &parse(&present))?;
        Ok((wanted != present).then_some(wanted))
    }
}

impl Step for SessionEnv {
    fn name(&self) -> &'static str {
        "write-session-env"
    }

    fn label(&self) -> &'static str {
        "Settings of the session"
    }

    fn plan(&self, settings: &Settings, _record: &Record) -> Result<Vec<String>> {
        let wanted = Self::wanted(settings)?;
        let path = path(&state_dir());
        Ok(wanted.map(|_| format!("write {} (administrators only)", path.display())).into_iter().collect())
    }

    fn apply(&self, settings: &Settings, record: &mut Record, _say: Say) -> Result<()> {
        let Some(text) = Self::wanted(settings)? else { return Ok(()) };
        let path = path(&state_dir());
        record.note(self.name(), "path", path.to_string_lossy())?;
        write_private(&path, &text)
    }

    fn undo(&self, _record: &Record, _say: Say) -> Result<()> {
        let path = path(&state_dir());
        match fs::remove_file(&path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                Err(error).with_context(|| path.display().to_string())
            }
            _ => Ok(()),
        }
    }
}

/// The rights first, on an empty file; the text next, on the disk; and only then its name.
fn write_private(path: &Path, text: &str) -> Result<()> {
    let beside = path.with_extension("env.new");
    let write = || -> Result<()> {
        let mut file = fs::File::create(&beside)?;
        rights::set(&beside, ADMINISTRATORS_ONLY)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        files::replace_file(&beside, path)?;
        // Some ways to replace a file keep the rights of the one before.
        rights::set(path, ADMINISTRATORS_ONLY)
    };
    write().with_context(|| path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{secret::Secret, windows::tests::settings};

    /// As the Python edition for Windows writes it.
    const FORMER: &str = "# Written by install\\steps\\write-session-env.ps1; read by install\\bin\\gamecore-session.\n# Administrators only: it holds the scraper credentials.\nGAMECORE_PATH=C:\\Program Files\\GameCore\nGAMECORE_DATA=C:\\Users\\Player\\Documents\\GameCore\nGAMECORE_BACKEND_PORT=8765\nGAMECORE_LAN_PORT=8443\nTHEGAMESDB_API_KEY=abc=def\"g\nSCREENSCRAPER_USER=player\n";

    // spec 11 R10
    #[test]
    fn the_file_of_the_python_edition_is_read_to_the_letter() {
        let values = parse(&format!("\u{feff}{FORMER}"));
        assert_eq!(values["GAMECORE_PATH"], r"C:\Program Files\GameCore");
        assert_eq!(values["THEGAMESDB_API_KEY"], "abc=def\"g");
        assert_eq!(values.len(), 6);
    }

    #[test]
    fn a_key_nobody_types_again_stays() {
        let mut settings = settings();
        settings.scraper_keys = vec![("SCREENSCRAPER_USER", Secret::new("other"))];
        let written = parse(&text(&settings, &parse(FORMER)).unwrap());
        assert_eq!(written["THEGAMESDB_API_KEY"], "abc=def\"g");
        assert_eq!(written["SCREENSCRAPER_USER"], "other");
        assert!(!written.contains_key("GAMECORE_CONSOLE_MODE"));
    }

    #[test]
    fn only_what_differs_from_a_console_is_said() {
        let mut settings = settings();
        settings.mode = Mode::Application;
        settings.trusts_network = Some(true);
        settings.media_index = false;
        let written = parse(&text(&settings, &Values::new()).unwrap());
        assert_eq!(written["GAMECORE_CONSOLE_MODE"], "0");
        assert_eq!(written["GAMECORE_TRUST_NETWORK"], "1");
        assert_eq!(written["GAMECORE_MEDIA_INDEX"], "0");
    }

    // spec 11 R11
    #[test]
    fn a_line_break_in_a_key_writes_no_second_variable() {
        let mut settings = settings();
        settings.scraper_keys = vec![("THEGAMESDB_API_KEY", Secret::new("a\nGAMECORE_PATH=x"))];
        assert!(text(&settings, &Values::new()).is_err());
    }
}
