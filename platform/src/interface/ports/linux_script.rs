//! The words of a `.sh`. Text only, so that the fake PC speaks like the real one and every test runs on both.

use std::path::{Path, PathBuf};

use crate::PortProgram;

pub fn comment(line: &str) -> Option<&str> {
    let line = line.trim();
    line.starts_with('#').then(|| line.trim_start_matches('#').trim())
}

pub fn expand(written: &str, script: &Path, home: &Path) -> PathBuf {
    let home = home.to_string_lossy();
    let mut path = written.replace("@HOME@", &home);
    if path == "~" || path.starts_with("~/") {
        path.replace_range(..1, &home);
    }
    script.parent().unwrap_or(Path::new("")).join(path)
}

pub fn text(program: &PortProgram<'_>) -> String {
    let folder = quoted(&program.folder.to_string_lossy());
    let folder = match program.folder.is_absolute() {
        true => folder,
        false => format!(r#""$(dirname -- "$0")"/{folder}"#),
    };
    let mut lines = vec!["#!/bin/sh".to_owned()];
    lines.extend(program.saves.iter().map(|save| format!("# gamecore-saves: {save}")));
    lines.push(format!("cd -- {folder} || exit 1"));
    lines.push(format!("exec ./{} {}", quoted(program.entry), program.args).trim_end().to_owned());
    lines.join("\n") + "\n"
}

/// One word for a shell, whatever is in it.
fn quoted(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 02 R62
    #[test]
    fn a_comment_starts_with_a_hash() {
        for line in ["# gamecore-saves: s", "  ##gamecore-saves: s  "] {
            assert_eq!(comment(line), Some("gamecore-saves: s"));
        }
        for line in ["", "echo # gamecore-saves: s", "rem gamecore-saves: s", ":: x"] {
            assert_eq!(comment(line), None, "{line}");
        }
    }

    // spec 02 R62
    #[test]
    fn the_home_and_the_folder_of_the_script_are_understood() {
        let place = |written| expand(written, Path::new("/d/emu/ps3/U.sh"), Path::new("/home/p"));
        assert_eq!(place("~/saves"), Path::new("/home/p/saves"));
        assert_eq!(place("~"), Path::new("/home/p"));
        assert_eq!(place("@HOME@/saves"), Path::new("/home/p/saves"));
        assert_eq!(place("/abs"), Path::new("/abs"));
        assert_eq!(place("~other/s"), Path::new("/d/emu/ps3/~other/s"));
        assert_eq!(place("s"), Path::new("/d/emu/ps3/s"));
    }

    #[test]
    fn a_script_starts_the_program_from_its_own_folder() {
        let saves = ["../../ports/It's/saves".to_owned()];
        let program = PortProgram {
            folder: Path::new("../../ports/It's"),
            entry: "a b",
            args: "--full",
            saves: &saves,
        };
        let expected = r#"#!/bin/sh
# gamecore-saves: ../../ports/It's/saves
cd -- "$(dirname -- "$0")"/'../../ports/It'\''s' || exit 1
exec ./'a b' --full
"#;
        assert_eq!(text(&program), expected);
        #[cfg(target_os = "linux")]
        assert!(
            text(&PortProgram { folder: Path::new("/g"), args: "", ..program })
                .ends_with("'/g' || exit 1\nexec ./'a b'\n")
        );
    }
}
