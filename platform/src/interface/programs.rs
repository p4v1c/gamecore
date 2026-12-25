//! Where emulators are, and how they are started. Spec 07 §1.3, §1.5, §5; 06 §1.11.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use crate::{Answer, Result};

/// The folders the tokens of a pack stand for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Places {
    pub root: PathBuf,
    pub data: PathBuf,
    pub home: PathBuf,
    /// Flatpak ids of the pack, in its order of preference. Empty for any other program.
    pub app_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launcher {
    pub program: PathBuf,
    pub args: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LauncherError {
    NotInstalled,
    /// The arguments cannot be split: a quote is not closed.
    BadArguments,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SdlVersion {
    Sdl2,
    Sdl3,
}

pub trait Programs: Send + Sync {
    /// Replaces `@HOME@ @GAMECORE_PATH@ @GAMECORE_DATA@ @EMULATORS@`, on Linux also `@FLATPAK_CONFIG@
    /// @FLATPAK_DATA@ @FLATPAK_CACHE@`. An unknown token stays as it is.
    fn expand(&self, text: &str, places: &Places) -> String;
    /// The program and arguments of a pack, tokens replaced, `@APPID@` answered on Linux.
    fn launcher(
        &self,
        path: &str,
        args: &str,
        places: &Places,
    ) -> std::result::Result<Launcher, LauncherError>;
    /// Whether a launcher written in the grid would start something: a file, or a name on `PATH`.
    fn is_launcher_there(&self, path: &str) -> bool;
    /// The first of these Flatpak ids that is installed. `Unavailable` on Windows.
    fn installed_app(&self, app_ids: &[String]) -> Result<Option<String>>;
    /// Windows: whether another program still holds the file. Linux: `false`.
    fn is_being_written(&self, path: &Path) -> bool;
    /// A name this system accepts for a file.
    fn safe_file_name(&self, name: &str) -> String;
    /// The SDL an emulator loads: of its Flatpak or that runtime's, or the DLL in its folder. `None`: it has
    /// none, and the answer of another library must never be given instead.
    fn sdl_library(&self, launcher: &Launcher, version: SdlVersion) -> Result<Option<PathBuf>>;
    /// Windows: sets these bits of a number that a program keeps in the registry of the player's account, and
    /// leaves the others. `key` is under `HKEY_CURRENT_USER`. Linux: nothing.
    fn set_registry_flags(&self, key: &str, name: &str, flags: u64) -> Result<()>;
    /// Runs an emulator to its end for a job without a window, in the folder of its program. It is given no
    /// screen on Linux, and no console on Windows. `TimedOut`: it was ended.
    fn run_unseen(&self, launcher: &Launcher, limit: Duration) -> Result<Answer>;
    /// The Flatpak applications that run now, whoever started them. `Unavailable` on Windows.
    fn running_apps(&self) -> Result<Vec<String>>;
}

/// Splits a line of arguments: quotes hold a word together and are taken away. `escapes`: a backslash makes
/// the next character an ordinary one, as in a shell; never on Windows, where it separates folders. `None`: a
/// quote is not closed.
pub fn split_words(line: &str, escapes: bool) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    let mut letters = line.chars();
    while let Some(letter) = letters.next() {
        match quote {
            Some(open) if letter == open => quote = None,
            Some('"') if escapes && letter == '\\' => {
                let next = letters.next()?;
                let word = word.get_or_insert_default();
                if !matches!(next, '"' | '\\') {
                    word.push('\\');
                }
                word.push(next);
            }
            Some(_) => word.get_or_insert_default().push(letter),
            None if matches!(letter, '"' | '\'') => {
                word.get_or_insert_default();
                quote = Some(letter);
            }
            None if letter.is_whitespace() => words.extend(word.take()),
            None if escapes && letter == '\\' => word.get_or_insert_default().push(letters.next()?),
            None => word.get_or_insert_default().push(letter),
        }
    }
    if quote.is_some() {
        return None;
    }
    words.extend(word);
    Some(words)
}

/// The application a `flatpak run` starts: the first word after `run` that is not an option.
pub fn flatpak_app<S: AsRef<str>>(args: &[S]) -> Option<&str> {
    let mut words = args.iter().map(AsRef::as_ref).skip_while(|word| *word != "run").skip(1);
    words.find(|word| !word.starts_with('-'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(line: &str, escapes: bool) -> Vec<String> {
        split_words(line, escapes).unwrap()
    }

    #[test]
    fn quotes_hold_a_word_together() {
        let line = r#"--config '/home/a b/nes.cfg' "x y"z "" --"#;
        for escapes in [true, false] {
            assert_eq!(split(line, escapes), ["--config", "/home/a b/nes.cfg", "x yz", "", "--"]);
            assert_eq!(split_words("a 'b", escapes), None);
            assert!(split("  ", escapes).is_empty());
        }
    }

    #[test]
    fn a_backslash_is_an_escape_on_linux_only() {
        assert_eq!(split(r#"a\ b "c\"d" "e\f""#, true), ["a b", "c\"d", r"e\f"]);
        assert_eq!(split(r#"C:\Games\x.iso "D:\My Games\y""#, false), [r"C:\Games\x.iso", r"D:\My Games\y"]);
    }

    // spec 07 R9
    #[test]
    fn the_application_is_the_first_word_after_run_that_is_no_option() {
        assert_eq!(flatpak_app(&["run", "--branch=stable", "org.x.Y", "-f"]), Some("org.x.Y"));
        assert_eq!(flatpak_app(&["run", "-f"]), None);
        assert_eq!(flatpak_app(&["org.x.Y"]), None);
    }
}
