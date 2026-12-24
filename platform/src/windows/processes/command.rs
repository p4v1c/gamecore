//! The text Windows starts a program from: one command line and one block of variables.

use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    os::windows::ffi::OsStrExt,
    path::Path,
};

use crate::EnvChange;

/// Of our own variables, what a program with the player's rights is told. The others hold passwords.
const TOLD: [&str; 4] = ["GAMECORE_", "SDL_", "PYTHONUTF8", "SSL_CERT_FILE"];

/// By their name in capitals, as Windows compares them.
type Variables = BTreeMap<OsString, (OsString, OsString)>;

/// Ends with a zero.
pub fn line(program: &Path, args: &[OsString]) -> Vec<u16> {
    let is_script = program.extension().is_some_and(|end| end.eq_ignore_ascii_case("cmd"));
    let words = [program.as_os_str()].into_iter().chain(args.iter().map(OsString::as_os_str));
    let mut line = Vec::new();
    if is_script {
        // CreateProcess would start `cmd.exe` by itself, but quotes only a path with a space: `A&B.cmd` was
        // cut at the `&`. The script is read as UTF-8, what Notepad writes. `chcp` by its full path, as this
        // starts where the network writes.
        let system = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_owned()) + r"\System32";
        let start = format!(r#""{system}\cmd.exe" /d /v:off /s /c ""{system}\chcp.com" 65001 >nul & "#);
        line.extend(start.encode_utf16());
        for (at, word) in words.enumerate() {
            // `cmd` has no way to write a quote inside quotes, and no path holds one.
            line.extend((at > 0).then_some(SPACE));
            line.push(QUOTE);
            line.extend(word.encode_wide().filter(|letter| *letter != QUOTE));
            line.push(QUOTE);
        }
        line.push(QUOTE);
    } else {
        for (at, word) in words.enumerate() {
            line.extend((at > 0).then_some(SPACE));
            quote(word, &mut line);
        }
    }
    line.push(0);
    line
}

const SPACE: u16 = b' ' as u16;
const QUOTE: u16 = b'"' as u16;
const BACKSLASH: u16 = b'\\' as u16;

/// As every C program reads its line: a backslash counts only before a quote.
fn quote(word: &OsStr, line: &mut Vec<u16>) {
    line.push(QUOTE);
    let mut backslashes = 0;
    for letter in word.encode_wide() {
        match letter {
            BACKSLASH => backslashes += 1,
            QUOTE => {
                line.extend(std::iter::repeat_n(BACKSLASH, backslashes + 1));
                backslashes = 0;
            }
            _ => backslashes = 0,
        }
        line.push(letter);
    }
    line.extend(std::iter::repeat_n(BACKSLASH, backslashes));
    line.push(QUOTE);
}

/// The variables of the server with the changes of the game.
pub fn own_variables(change: &EnvChange) -> Variables {
    let mut variables = Variables::new();
    std::env::vars_os().for_each(|(name, value)| add(&mut variables, name, value));
    for name in &change.remove {
        variables.remove(&name.to_ascii_uppercase());
    }
    change.set.iter().for_each(|(name, value)| add(&mut variables, name.clone(), value.clone()));
    variables
}

/// Those of the player, with what `TOLD` names of ours.
pub fn told(player: Vec<(OsString, OsString)>, ours: Variables) -> Variables {
    let mut variables = Variables::new();
    player.into_iter().for_each(|(name, value)| add(&mut variables, name, value));
    let is_told = |name: &OsString| TOLD.iter().any(|start| name.to_string_lossy().starts_with(start));
    variables.extend(ours.into_iter().filter(|(name, _)| is_told(name)));
    variables
}

fn add(variables: &mut Variables, name: OsString, value: OsString) {
    variables.insert(name.to_ascii_uppercase(), (name, value));
}

/// `NAME=value` one after the other, each with a zero, and one more at the end.
pub fn block(variables: &Variables) -> Vec<u16> {
    let mut block = Vec::new();
    for (name, value) in variables.values() {
        block.extend(name.encode_wide().chain([u16::from(b'=')]).chain(value.encode_wide()).chain([0]));
    }
    block.push(0);
    block
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(program: &str, args: &[&str]) -> String {
        let args: Vec<OsString> = args.iter().map(OsString::from).collect();
        String::from_utf16(&line(Path::new(program), &args)).unwrap()
    }

    // spec 05 R14
    #[test]
    fn a_word_comes_out_as_it_went_in() {
        assert_eq!(text(r"C:\a b\e.exe", &[r"D:\roms\"]), "\"C:\\a b\\e.exe\" \"D:\\roms\\\\\"\0");
        assert_eq!(text("e.exe", &[r#"a\"b"#, "#", ""]), "\"e.exe\" \"a\\\\\\\"b\" \"#\" \"\"\0");
    }

    // spec 05 R14
    #[test]
    fn a_script_with_an_ampersand_in_its_name_is_one_word() {
        let line = text(r"D:\A&B.cmd", &[]);
        assert!(line.ends_with("65001 >nul & \"D:\\A&B.cmd\"\"\0"), "{line}");
    }

    // spec 05 R60
    #[test]
    fn the_secrets_of_the_server_are_not_told() {
        let one = |name: &str| (OsString::from(name), OsString::from("x"));
        let mut ours = Variables::new();
        for name in ["SCREENSCRAPER_PASSWORD", "GameCore_Job", "Path"] {
            add(&mut ours, name.into(), "server".into());
        }
        let told = told(vec![one("PATH"), one("TEMP")], ours);
        let names: Vec<_> = told.values().map(|(name, _)| name.to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["GameCore_Job", "PATH", "TEMP"]);
        assert_eq!(told[&OsString::from("PATH")].1, "x");
        assert!(block(&told).ends_with(&[u16::from(b'x'), 0, 0]));
    }
}
