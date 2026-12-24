//! The install record the Python edition for Linux left: `manifest.env` and its lists. Spec 11 §3.2.
//!
//! Only read, and turned into the record of this edition: a PC it installed can be repaired and uninstalled.

use std::{fs, io, path::Path};

use anyhow::{Context, Result};
use serde_json::{Map, Value};

/// The step of the record that holds what is not a setting, under the names of the Python edition.
pub const STEP: &str = "former-install";

/// Name in `manifest.env`, name in the record.
const SETTINGS: [(&str, &str); 6] = [
    ("USER_NAME", "ConsoleUser"),
    ("GAMECORE_PATH", "CodeRoot"),
    ("GAMECORE_DATA", "DataRoot"),
    ("WEB_PORT", "Port"),
    ("MODE", "Mode"),
    ("CONSOLE_MODE", "ConsoleMode"),
];
/// One name per line, beside it.
const LISTS: [&str; 3] = ["pacman-installed", "flatpak-installed", "flatpak-overrides"];

/// The files of that record.
pub fn files() -> impl Iterator<Item = &'static str> {
    ["manifest.env"].into_iter().chain(LISTS)
}

/// `None`: that edition did not install this PC.
pub fn read(state: &Path) -> Result<Option<Map<String, Value>>> {
    let path = state.join("manifest.env");
    let Some(text) = read_text(&path)? else { return Ok(None) };
    let (mut settings, mut rest) = (Map::new(), Map::new());
    for line in text.lines().filter(|line| !line.trim().is_empty() && !line.starts_with('#')) {
        let (key, value) = line.split_once('=').with_context(|| format!("{}: {line}", path.display()))?;
        let value = unquote(value).with_context(|| format!("{}: {key} is cut short", path.display()))?;
        match SETTINGS.iter().find(|(former, _)| *former == key) {
            Some((_, name)) => settings.insert((*name).to_owned(), value.into()),
            None => rest.insert(key.to_owned(), value.into()),
        };
    }
    // Every install before the setting was a console; before the two roots, the data was with the program.
    settings.entry("ConsoleMode").or_insert("1".into());
    if let Some(root) = settings.get("CodeRoot").cloned() {
        settings.entry("DataRoot").or_insert(root);
    }
    for name in LISTS {
        if let Some(text) = read_text(&state.join(name))? {
            rest.insert(name.to_owned(), text.lines().filter(|line| !line.is_empty()).collect());
        }
    }
    let mut record = Map::new();
    record.insert("settings".to_owned(), settings.into());
    record.insert(STEP.to_owned(), rest.into());
    Ok(Some(record))
}

fn read_text(path: &Path) -> Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| path.display().to_string()),
    }
}

/// Reads what `printf %q` of bash writes: `a\ b`, `''`, `$'a\nb'`. `None`: a quote is left open.
fn unquote(written: &str) -> Option<String> {
    let mut out = Vec::new();
    let mut bytes = written.trim_end().bytes().peekable();
    while let Some(byte) = bytes.next() {
        match byte {
            b'\\' => out.push(bytes.next()?),
            b'$' if bytes.peek() == Some(&b'\'') => {
                bytes.next();
                loop {
                    match bytes.next()? {
                        b'\'' => break,
                        b'\\' => out.push(escaped(&mut bytes)?),
                        plain => out.push(plain),
                    }
                }
            }
            b'\'' => loop {
                match bytes.next()? {
                    b'\'' => break,
                    plain => out.push(plain),
                }
            },
            plain => out.push(plain),
        }
    }
    String::from_utf8(out).ok()
}

/// What follows a backslash inside `$'...'`: three octal digits for a byte that is not ASCII.
fn escaped(bytes: &mut std::iter::Peekable<std::str::Bytes<'_>>) -> Option<u8> {
    Some(match bytes.next()? {
        b'n' => b'\n',
        b't' => b'\t',
        b'r' => b'\r',
        b'a' => 7,
        b'b' => 8,
        b'v' => 11,
        b'f' => 12,
        b'e' | b'E' => 27,
        first @ b'0'..=b'7' => {
            let mut code = u32::from(first - b'0');
            for _ in 0..2 {
                let Some(digit) = bytes.next_if(|next| (b'0'..=b'7').contains(next)) else { break };
                code = code * 8 + u32::from(digit - b'0');
            }
            u8::try_from(code).ok()?
        }
        plain => plain,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_read_as_bash_wrote_them() {
        for (written, value) in [
            ("/opt/GameCore", "/opt/GameCore"),
            ("''", ""),
            (r"a\ b\'c\\", r"a b'c\"),
            (r"$'two\nlines \303\251'", "two\nlines \u{e9}"),
        ] {
            assert_eq!(unquote(written).as_deref(), Some(value), "{written}");
        }
        assert_eq!(unquote("$'open"), None);
    }

    #[test]
    fn a_record_of_the_python_edition_is_read_whole() {
        let state = tempfile::tempdir().unwrap();
        assert!(read(state.path()).unwrap().is_none());
        let text = "USER_CREATED=0\nUSER_NAME=player\nGAMECORE_PATH=/opt/GameCore\nWEB_PORT=8765\nMODE=full\nCADDYFILE_BACKUP=''\n";
        fs::write(state.path().join("manifest.env"), text).unwrap();
        fs::write(state.path().join("pacman-installed"), "caddy\nunclutter\n").unwrap();
        let record = Value::from(read(state.path()).unwrap().unwrap());
        assert_eq!(record["settings"]["DataRoot"], "/opt/GameCore");
        assert_eq!(record["settings"]["ConsoleMode"], "1");
        assert_eq!(record[STEP]["USER_CREATED"], "0");
        assert_eq!(record[STEP]["pacman-installed"], serde_json::json!(["caddy", "unclutter"]));
    }
}
