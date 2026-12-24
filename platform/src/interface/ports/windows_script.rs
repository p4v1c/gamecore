//! The words of a `.cmd`, and of the command line of Windows. Text only, so that the fake PC speaks like the
//! real one and every test runs on both.

use std::path::{Path, PathBuf};

use crate::{PortProgram, roots::Roots};

/// The only names expanded in a header, and what they are under the home.
const HOME_FOLDERS: [(&str, &[&str]); 3] =
    [("@HOME@", &[]), ("%LOCALAPPDATA%", &["AppData", "Local"]), ("%APPDATA%", &["AppData", "Roaming"])];

/// `rem`, `@rem`, `::` and `#`.
pub fn comment(line: &str) -> Option<&str> {
    let line = line.trim();
    let line = line.strip_prefix('@').unwrap_or(line).trim_start();
    if line.starts_with('#') {
        return Some(line.trim_start_matches('#').trim());
    }
    if line.starts_with("::") {
        return Some(line.trim_start_matches(':').trim());
    }
    let (word, rest) = line.split_at_checked(3)?;
    let is_whole = !rest.starts_with(|next: char| next.is_alphanumeric() || next == '_');
    (word.eq_ignore_ascii_case("rem") && is_whole).then(|| rest.trim())
}

pub fn expand(written: &str, script: &Path, home: &Path) -> PathBuf {
    let mut path = written.trim_matches('"').to_owned();
    if path == "~" || path.starts_with("~/") || path.starts_with(r"~\") {
        path.replace_range(..1, "@HOME@");
    }
    for (name, folders) in HOME_FOLDERS {
        let mut folder = home.to_owned();
        folder.extend(folders);
        path = replace_any_case(&path, name, &folder.to_string_lossy());
    }
    script.parent().unwrap_or(Path::new("")).join(path)
}

/// `name` is ASCII and in upper case.
fn replace_any_case(text: &str, name: &str, with: &str) -> String {
    // The same length as `text`: only ASCII letters change.
    let upper = text.to_ascii_uppercase();
    let mut replaced = String::new();
    let mut from = 0;
    for (at, _) in upper.match_indices(name) {
        replaced.push_str(text.get(from..at).unwrap_or_default());
        replaced.push_str(with);
        from = at + name.len();
    }
    replaced.push_str(text.get(from..).unwrap_or_default());
    replaced
}

pub fn text(program: &PortProgram<'_>) -> String {
    let folder = program.folder.to_string_lossy().replace('%', "%%");
    let folder = if program.folder.is_absolute() { folder } else { format!("%~dp0{folder}") };
    let mut lines: Vec<String> =
        program.saves.iter().map(|save| format!("rem gamecore-saves: {save}")).collect();
    lines.push(format!(r#"cd /d "{folder}" || exit /b 1"#));
    let start = format!(r#"".\{}" {}"#, program.entry.replace('%', "%%"), program.args);
    lines.push(start.trim_end().to_owned());
    if !lines.iter().all(|line| line.is_ascii()) {
        // By its full path: the script starts in the ROM folder, where the network writes, and `cmd.exe` would
        // run a chcp.bat sent there, as administrator.
        lines.insert(0, r#""%SystemRoot%\System32\chcp.com" 65001 >nul"#.to_owned());
    }
    format!("@echo off\r\n{}\r\n", lines.join("\r\n"))
}

/// `cmd.exe` takes what is between two `%` for a variable, whatever the quotes.
pub fn name_fault(name: &str) -> Option<&'static str> {
    let is_bad = name.matches('%').count() > 1;
    is_bad.then_some("Windows cannot start a file with two % in its name. Rename it.")
}

/// The arguments as one line that a program of Windows splits into the same words again.
pub fn command_line(args: &[String]) -> String {
    args.iter().map(|word| quoted(word)).collect::<Vec<_>>().join(" ")
}

fn quoted(word: &str) -> String {
    if !word.is_empty() && !word.contains([' ', '\t', '"']) {
        return word.to_owned();
    }
    let mut line = String::from('"');
    let mut slashes = 0;
    for letter in word.chars() {
        // In front of a quote, and there only, a backslash is written twice.
        if letter == '"' {
            line.extend(std::iter::repeat_n('\\', slashes + 1));
        }
        slashes = if letter == '\\' { slashes + 1 } else { 0 };
        line.push(letter);
    }
    line.extend(std::iter::repeat_n('\\', slashes));
    line.push('"');
    line
}

/// The folders `session.env` names, over those already found: `NAME=value` to the letter, without quotes.
pub fn installed_folders(text: &str, found: Roots) -> Roots {
    let mut roots = found;
    for line in text.trim_start_matches('\u{feff}').lines() {
        match line.split_once('=').map(|(name, value)| (name.trim(), value.trim())) {
            Some(("GAMECORE_PATH", value)) if !value.is_empty() => roots.root = value.into(),
            Some(("GAMECORE_DATA", value)) if !value.is_empty() => roots.data = value.into(),
            _ => {}
        }
    }
    roots
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 02 R62
    #[test]
    fn every_way_to_write_a_comment_is_read() {
        let lines = [
            "rem gamecore-saves: s",
            "@REM  gamecore-saves: s",
            ":: gamecore-saves: s",
            "  # gamecore-saves: s",
        ];
        for line in lines {
            assert_eq!(comment(line), Some("gamecore-saves: s"), "{line}");
        }
        for line in ["", "echo gamecore-saves: s", "removed gamecore-saves: s", ":label", "é"] {
            assert_eq!(comment(line), None, "{line}");
        }
        assert_eq!(comment("rem"), Some(""));
    }

    // spec 02 R62
    #[test]
    fn the_folders_of_the_home_are_understood_in_any_case() {
        let place = |written| expand(written, Path::new("emu/ps3/U.cmd"), Path::new("home"));
        let home = Path::new("home");
        // The name of the home is relative here, so it is joined to the folder of the script.
        let there = |path: &str| Path::new("emu/ps3").join(home).join(path);
        assert_eq!(place("~/Saved Games/U"), there("Saved Games/U"));
        assert_eq!(place("@home@/saves"), there("saves"));
        assert_eq!(place("%LocalAppData%/U"), there("AppData/Local/U"));
        assert_eq!(place("\"%APPDATA%/Été\""), there("AppData/Roaming/Été"));
        assert_eq!(place("s"), Path::new("emu/ps3/s"));
        assert_eq!(place("%TEMP%/s"), Path::new("emu/ps3/%TEMP%/s"));
    }

    // spec 02 R67
    #[test]
    fn a_script_needs_nothing_of_the_folder_the_network_writes_in() {
        let saves = [r"..\..\ports\Été 100%\saves".to_owned()];
        let folder = Path::new(r"..\..\ports\Été 100%");
        let program = PortProgram { folder, entry: "Game 1%.exe", args: "--full", saves: &saves };
        let expected = [
            "@echo off",
            r#""%SystemRoot%\System32\chcp.com" 65001 >nul"#,
            r"rem gamecore-saves: ..\..\ports\Été 100%\saves",
            r#"cd /d "%~dp0..\..\ports\Été 100%%" || exit /b 1"#,
            r#"".\Game 1%%.exe" --full"#,
            "",
        ];
        assert_eq!(text(&program), expected.join("\r\n"));
        let plain = PortProgram { folder: Path::new("g"), entry: "g.exe", args: "", saves: &[] };
        assert_eq!(text(&plain), "@echo off\r\ncd /d \"%~dp0g\" || exit /b 1\r\n\".\\g.exe\"\r\n");
    }

    #[test]
    fn a_line_is_split_into_the_same_words_again() {
        let line =
            |words: &[&str]| command_line(&words.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>());
        assert_eq!(line(&["port", "allow", r"snes9x\A B.cmd"]), r#"port allow "snes9x\A B.cmd""#);
        assert_eq!(line(&["", r"C:\a b\", r#"say "hi""#, r"C:\x\"]), r#""" "C:\a b\\" "say \"hi\"" C:\x\"#);
        assert_eq!(line(&[r#"a\"b"#]), r#""a\\\"b""#);
    }

    #[test]
    fn the_folders_come_from_the_installation() {
        let found = Roots { root: "c".into(), data: "c".into(), state: "s".into(), home: "h".into() };
        let text = "\u{feff}# note\r\nGAMECORE_PATH=C:\\G\r\nSECRET=x\r\nGAMECORE_DATA=D:\\Été = 1\r\n";
        let roots = installed_folders(text, found.clone());
        assert_eq!((roots.root, roots.data), ("C:\\G".into(), "D:\\Été = 1".into()));
        assert_eq!(installed_folders("GAMECORE_DATA=", found.clone()), found);
    }
}
