//! Windows: a `.url` for each game the stores have installed. It also works from Explorer:
//!
//! ```text
//! [InternetShortcut]
//! URL=steam://rungameid/620
//! [GameCore]
//! Id=steam:620
//! ```
//!
//! It holds an id and never a program: what runs is looked up in the records of the store at the launch, so a
//! file sent over the network cannot name a command.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    sync::LazyLock,
};

use platform::files;
use regex::Regex;

use super::{
    names::{Wanted, plan},
    stores::{Game, Store},
};
use crate::foundation::errors::Result;

const SUFFIX: &str = ".url";
const LONGEST_NAME: usize = 120;
const LONGEST_FILE: u64 = 16 * 1024;

fn pattern(text: &str) -> Option<Regex> {
    Regex::new(text).ok()
}

static ADDRESS: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(
        r"^(steam://rungameid/\d+|com\.epicgames\.launcher://apps/[\w%.:-]+(\?action=launch(&silent=true)?)?|uplay://launch/\d+(/\d+)?)$",
    )
});
/// What Windows adds to the name of a new shortcut, in English and in French; the `.exe` when it shows them.
static NEW: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"(?i)^(.+?)(?:\.exe)? - (?:Shortcut|Raccourci)(?: \(\d+\))?\.lnk$"));
static RESERVED: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"(?i)^(con|prn|aux|nul|com\d|lpt\d)(\..*)?$"));

/// What a `.url` is for.
#[derive(Debug, Default, PartialEq)]
pub struct Shortcut {
    /// Of a store. Empty for GOG, whose games start without it.
    pub url: String,
    /// Empty when we did not write it.
    pub id: String,
}

impl Shortcut {
    /// `None`: it opens something else than a game of a store.
    pub fn read(path: &Path) -> Option<Self> {
        let (url, id) = fields(path)?;
        if id.strip_prefix("gog:").is_some_and(is_number) {
            return Some(Self { url: String::new(), id });
        }
        ADDRESS.as_ref()?.is_match(&url).then_some(Self { url, id })
    }
}

fn is_number(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// `[InternetShortcut] URL` and `[GameCore] Id`.
fn fields(path: &Path) -> Option<(String, String)> {
    if fs::metadata(path).ok()?.len() > LONGEST_FILE {
        return None;
    }
    let bytes = files::read_shared(path).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let (mut section, mut url, mut id) = (String::new(), String::new(), String::new());
    for line in text.trim_start_matches('\u{feff}').lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[').and_then(|line| line.strip_suffix(']')) {
            section = name.to_lowercase();
        } else if let Some((key, value)) = line.split_once('=') {
            match (section.as_str(), key.trim().to_lowercase().as_str()) {
                ("internetshortcut", "url") => value.trim().clone_into(&mut url),
                ("gamecore", "id") => value.trim().clone_into(&mut id),
                _ => {}
            }
        }
    }
    Some((url, id))
}

/// The id of a file we wrote.
fn own_id(path: &Path) -> Option<String> {
    let (_, id) = fields(path)?;
    let (store, rest) = id.split_once(':')?;
    (["steam", "epic", "gog"].contains(&store) && !rest.is_empty()).then_some(id)
}

fn text_of(game: &Game) -> String {
    format!("[InternetShortcut]\r\nURL={}\r\n[GameCore]\r\nId={}\r\n", game.url, game.id)
}

/// A title as the name of a file of Windows.
fn stem(title: &str) -> String {
    let is_forbidden = |letter: char| letter.is_control() || r#"<>:"/\|?*"#.contains(letter);
    let plain: String = title
        .chars()
        .filter(|letter| !"\u{2122}\u{ae}\u{a9}".contains(*letter))
        .map(|letter| if is_forbidden(letter) { ' ' } else { letter })
        .collect();
    let plain = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    let short: String = plain.trim_matches([' ', '.']).chars().take(LONGEST_NAME).collect();
    let short = short.trim_end_matches([' ', '.']);
    if short.is_empty() {
        "Game".to_owned()
    } else if RESERVED.as_ref().is_some_and(|rule| rule.is_match(short)) {
        format!("{short} -")
    } else {
        short.to_owned()
    }
}

/// `Celeste - Shortcut.lnk` becomes `Celeste.lnk`: covers are looked up by that name. Never over another file,
/// nor one the player allowed: the permission is for its name.
pub fn rename_new_ones(folder: &Path, is_allowed: impl Fn(&Path) -> bool) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let (path, name) = (entry.path(), entry.file_name().to_string_lossy().into_owned());
        let better = NEW.as_ref().and_then(|rule| Some(rule.captures(&name)?.get(1)?.as_str().to_owned()));
        let Some(better) = better.map(|stem| folder.join(format!("{stem}.lnk"))) else { continue };
        if !better.exists()
            && !is_allowed(&path)
            && let Err(error) = fs::rename(&path, &better)
        {
            log::warn!("{name}: it keeps its name: {error}");
        }
    }
}

/// Makes the folder say what the stores have.
pub fn sync(folder: &Path, stores: &BTreeMap<&'static str, Store>) -> Result<()> {
    let mut games: Vec<&Game> = stores.values().flat_map(|store| &store.games).collect();
    games.sort_by(|a, b| a.id.cmp(&b.id));
    let (mut ours, mut others) = (BTreeMap::new(), BTreeSet::new());
    if folder.is_dir() {
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let id = name.to_lowercase().ends_with(SUFFIX).then(|| own_id(&entry.path())).flatten();
            match id {
                Some(id) => drop(ours.insert(name, id)),
                None => drop(others.insert(name.to_lowercase())),
            }
        }
    }
    let is_gone = |id: &String| {
        let store = id.split(':').next().and_then(|store| stores.get(store));
        store.is_some_and(|store| store.is_whole) && !games.iter().any(|game| game.id == *id)
    };
    let gone: BTreeSet<String> =
        ours.iter().filter(|(_, id)| is_gone(id)).map(|(name, _)| name.clone()).collect();
    let wanted: Vec<Wanted> = games
        .iter()
        .map(|game| {
            let (title, store) = (stem(&game.name), game.id.split(':').next().unwrap_or_default());
            let names =
                [title.clone(), format!("{title} - {store}"), format!("{title} - {}", stem(&game.id))];
            Wanted {
                id: game.id.clone(),
                names: names.map(|name| name + SUFFIX).into(),
                is_ready: game.is_ready,
            }
        })
        .collect();
    let plan = plan(&wanted, &ours, &gone, &others);
    if !plan.is_empty() {
        fs::create_dir_all(folder)?;
    }
    for (name, at) in &plan {
        if let Some(game) = games.get(*at)
            && ours.get(name) != Some(&game.id)
        {
            files::write_atomically(&folder.join(name), text_of(game).as_bytes())?;
        }
    }
    for name in gone.iter().filter(|name| !plan.contains_key(*name)) {
        fs::remove_file(folder.join(name))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(id: &str, name: &str) -> Game {
        Game {
            id: id.into(),
            name: name.into(),
            url: format!("steam://rungameid/{}", &id[6..]),
            is_ready: true,
            ..Game::default()
        }
    }

    fn names(folder: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    // spec 07 R54
    #[test]
    fn the_folder_follows_the_stores_and_the_player_s_files_stay() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().join("lutris");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("Hades.url"), "[InternetShortcut]\nURL=steam://rungameid/9\n").unwrap();
        fs::write(folder.join("Mine.cmd"), "").unwrap();
        let mut stores: BTreeMap<_, _> = BTreeMap::new();
        let store = |games: Vec<Game>, is_whole| Store { games, is_whole };
        stores.insert("steam", store(vec![game("steam:1", "Portal™ 2: x?"), game("steam:2", "Hades")], true));
        sync(&folder, &stores).unwrap();
        let both = ["Hades - steam.url", "Hades.url", "Mine.cmd", "Portal 2 x.url"];
        assert_eq!(names(&folder), both);
        let read = Shortcut::read(&folder.join("Portal 2 x.url")).unwrap();
        assert_eq!((read.url.as_str(), read.id.as_str()), ("steam://rungameid/1", "steam:1"));

        // A disk that is not plugged in takes nothing away; a renamed game keeps its file.
        stores.insert("steam", store(vec![game("steam:2", "Hades II")], false));
        sync(&folder, &stores).unwrap();
        assert_eq!(names(&folder), both);
        stores.insert("steam", store(vec![game("steam:2", "Hades II")], true));
        sync(&folder, &stores).unwrap();
        assert_eq!(names(&folder), ["Hades - steam.url", "Hades.url", "Mine.cmd"]);
        sync(&folder, &BTreeMap::new()).unwrap();
        assert_eq!(names(&folder).len(), 3, "a store that cannot be read says nothing");
    }

    #[test]
    fn only_a_game_of_a_store_starts() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("x.url");
        let read = |text: &str| {
            fs::write(&path, text).unwrap();
            Shortcut::read(&path)
        };
        assert!(read("[InternetShortcut]\r\nURL=uplay://launch/12/0\r\n").is_some());
        assert!(read("\u{feff}[InternetShortcut]\nurl = steam://rungameid/5\n").is_some());
        assert_eq!(read("[GameCore]\nId=gog:12\nURL=x").unwrap().id, "gog:12");
        for refused in [
            "https://example.org",
            "file:///C:/Windows/System32/cmd.exe",
            "steam://rungameid/5 -x",
            "steam://uninstall/5",
        ] {
            assert_eq!(read(&format!("[InternetShortcut]\nURL={refused}\n")), None, "{refused}");
        }
        assert_eq!(read("[Other]\nURL=steam://rungameid/5\n"), None);
    }

    #[test]
    fn a_title_becomes_a_name_windows_takes() {
        assert_eq!(stem("  Half-Life®: Alyx / VR. "), "Half-Life Alyx VR");
        assert_eq!((stem("Con"), stem("???")), ("Con -".to_owned(), "Game".to_owned()));
        assert_eq!(stem(&"é".repeat(200)).chars().count(), LONGEST_NAME);
    }

    #[test]
    fn a_new_shortcut_gets_the_name_of_its_game() {
        let folder = tempfile::tempdir().unwrap();
        for name in
            ["Celeste.exe - Shortcut (2).lnk", "Doom - Raccourci.lnk", "Doom.lnk", "Mine - Shortcut.lnk"]
        {
            fs::write(folder.path().join(name), name).unwrap();
        }
        rename_new_ones(folder.path(), |path| path.ends_with("Mine - Shortcut.lnk"));
        assert_eq!(
            names(folder.path()),
            ["Celeste.lnk", "Doom - Raccourci.lnk", "Doom.lnk", "Mine - Shortcut.lnk"]
        );
        assert_eq!(fs::read(folder.path().join("Doom.lnk")).unwrap(), b"Doom.lnk");
    }
}
