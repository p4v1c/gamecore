//! Which session SDDM opens by itself. It reads every file of its folder in the order of the names, whatever
//! their extension, then `/etc/sddm.conf`: for each key the last one wins.

use std::{fs, path::Path};

use anyhow::{Context, Result};

use super::super::{pc::Pc, written::write};

pub const FOLDER: &str = "/etc/sddm.conf.d";
/// After every other name a desktop uses.
pub const OURS: &str = "/etc/sddm.conf.d/zz-gamecore-autologin.conf";
const LAST: &str = "/etc/sddm.conf";
const SECTION: &str = "[Autologin]";

/// What SDDM will do, and the file that says so.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Chosen {
    pub session: String,
    pub user: String,
    /// The file of the session. Empty: none does.
    pub by: String,
    /// Nobody but root may read them: the answer may be another one.
    pub unreadable: Vec<String>,
}

/// The value of a key of the section, if the text has it.
fn value(text: &str, key: &str) -> Option<String> {
    let mut is_in = false;
    let mut found = None;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            is_in = line == SECTION;
        } else if is_in
            && let Some((name, value)) = line.split_once('=')
            && name.trim() == key
        {
            found = Some(value.trim().to_owned());
        }
    }
    found
}

/// The text without what decides the automatic sign-in. `None`: it has nothing of the kind.
pub fn without(text: &str) -> Option<String> {
    let mut is_in = false;
    let mut is_changed = false;
    let mut kept = String::new();
    for line in text.split_inclusive('\n') {
        let plain = line.trim();
        if plain.starts_with('[') {
            is_in = plain == SECTION;
        } else if is_in
            && let Some((name, _)) = plain.split_once('=')
            && ["User", "Session", "Relogin"].contains(&name.trim())
        {
            is_changed = true;
            continue;
        }
        kept.push_str(line);
    }
    is_changed.then_some(kept)
}

/// Every file SDDM reads, the strongest last.
pub fn files(pc: &Pc) -> Vec<String> {
    let entries = fs::read_dir(pc.file(FOLDER)).into_iter().flatten().flatten();
    let names = entries.filter(|entry| entry.path().is_file());
    let mut paths: Vec<_> =
        names.map(|entry| format!("{FOLDER}/{}", entry.file_name().to_string_lossy())).collect();
    paths.sort();
    if pc.file(LAST).is_file() {
        paths.push(LAST.to_owned());
    }
    paths
}

pub fn chosen(pc: &Pc) -> Chosen {
    let mut chosen = Chosen::default();
    for path in files(pc) {
        let Ok(text) = fs::read_to_string(pc.file(&path)) else {
            chosen.unreadable.push(path);
            continue;
        };
        if let Some(user) = value(&text, "User") {
            chosen.user = user;
        }
        if let Some(session) = value(&text, "Session") {
            // As SDDM takes it: with its extension or not.
            chosen.session = session.trim_end_matches(".desktop").to_owned();
            chosen.by = path;
        }
    }
    chosen
}

/// Nothing in it is secret, and `status` reads it without root.
pub fn choose(pc: &Pc, session: &str, user: &str) -> Result<()> {
    let text = format!("{SECTION}\nUser={user}\nSession={session}\nRelogin=true\n");
    write(&pc.file(OURS), text.as_bytes(), 0o644)
}

/// Files of our name from another time, which would win over ours. Out of the folder: a copy left there under
/// another extension would still be read.
pub fn retire_ours(pc: &Pc, aside: &Path) -> Result<Vec<String>> {
    let mut retired = Vec::new();
    for path in files(pc) {
        let name = path.trim_start_matches(FOLDER).trim_start_matches('/');
        let file = pc.file(&path);
        if !name.starts_with("zz-gamecore-")
            || path == OURS
            || !fs::read_to_string(&file).is_ok_and(|text| text.contains(SECTION))
        {
            continue;
        }
        fs::create_dir_all(aside)?;
        fs::copy(&file, aside.join(name)).with_context(|| path.clone())?;
        fs::remove_file(&file).with_context(|| path.clone())?;
        retired.push(name.to_owned());
    }
    Ok(retired)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::linux::testing::pc;

    pub fn put(pc: &Pc, path: &str, text: &str) {
        write(&pc.file(path), text.as_bytes(), 0o644).unwrap();
    }

    // spec 11 R52
    #[test]
    fn the_last_file_wins_whatever_its_extension() {
        let (_folder, pc, _) = pc();
        assert_eq!(chosen(&pc), Chosen::default());
        put(
            &pc,
            "/etc/sddm.conf.d/kde_settings.conf",
            "[Autologin]\nUser=me\nSession=plasma\n[Users]\nSession=x\n",
        );
        assert_eq!((chosen(&pc).session.as_str(), chosen(&pc).user.as_str()), ("plasma", "me"));
        choose(&pc, "gamecore", "player").unwrap();
        assert_eq!((chosen(&pc).session.as_str(), chosen(&pc).user.as_str()), ("gamecore", "player"));
        put(&pc, &format!("{OURS}.pre-session"), "[Autologin]\nSession=plasma.desktop\n");
        assert_eq!(chosen(&pc).by, format!("{OURS}.pre-session"));
        assert_eq!(
            retire_ours(&pc, &pc.file("/var/aside")).unwrap(),
            ["zz-gamecore-autologin.conf.pre-session"]
        );
        assert_eq!(chosen(&pc).session, "gamecore");
        assert_eq!(fs::read_dir(pc.file("/var/aside")).unwrap().count(), 1);
        put(&pc, LAST, "[Autologin]\nSession=\n");
        assert_eq!((chosen(&pc).session.as_str(), chosen(&pc).by.as_str()), ("", LAST));
    }

    #[test]
    fn only_the_sign_in_leaves_a_file_of_the_desktop() {
        let text = "[Autologin]\nRelogin=false\nSession=plasma\nUser=me\nOther=1\n\n[Users]\nUser=kept\n";
        assert_eq!(without(text).unwrap(), "[Autologin]\nOther=1\n\n[Users]\nUser=kept\n");
        assert_eq!(without("[Theme]\nCurrent=breeze\n"), None);
    }

    // spec 11 R54
    #[test]
    fn everybody_may_read_which_session_was_chosen() {
        use std::os::unix::fs::PermissionsExt;
        let (_folder, pc, _) = pc();
        choose(&pc, "gamecore", "player").unwrap();
        assert_eq!(fs::metadata(pc.file(OURS)).unwrap().permissions().mode() & 0o777, 0o644);
    }
}
