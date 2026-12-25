//! The list of games of one tile, as the interface shows it. Spec 02 §1.2.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use platform::files;

use super::{
    discs,
    kept::Draft,
    scan::{self, PortAnswer, Rules, Shown},
};
use crate::{
    App,
    foundation::text,
    library::{
        self, Game,
        ids::{self, formats, names},
    },
    media,
    packs::{self, LocalFormat, Tile},
    ports,
};

/// MAME's own command line in a file. It may start programs, so `ports` looks into it.
const MAME_COMMAND: &str = ".cmd";

/// The native ports among them. Empty for an application, and for a folder that is not there: a disk that was
/// pulled is no error. Blocks.
pub fn list(app: &App, tile: &Tile) -> Arc<[Game]> {
    let Some((folder, rules)) = place(app, tile) else { return Arc::default() };
    let pack = library::pack_of(app, tile);
    if let Some(pack) = &pack {
        packs::sync_library(app, pack, &folder);
    }
    let shows_extension =
        pack.as_ref().and_then(|pack| pack.roms.as_ref()).is_none_or(|roms| roms.show_extension);
    let format = pack.and_then(|pack| pack.local_media.as_ref().map(|media| media.format));

    let ask_port = |path: &Path| ask_port(app, tile, path);
    let made_for = format!("{} {rules:?} {shows_extension} {format:?}", folder.display());
    if let Some(games) = app.library.lists.fresh(&tile.id, &made_for, ask_port) {
        return games;
    }
    let is_on_our_disk = files::is_same_disk(&app.paths.roots().data, &folder).unwrap_or(false);
    let draft = Draft::new(made_for, &folder, is_on_our_disk);
    let scan = match scan::scan(&folder, &rules, ask_port) {
        Ok(scan) => scan,
        Err(error) => {
            // Not kept: a folder that can be read again has the same date.
            log::debug!("{}: {error}", folder.display());
            return Arc::default();
        }
    };
    let games: Arc<[Game]> =
        scan.shown.into_iter().map(|shown| describe(shown, &rules, format, shows_extension)).collect();
    if app.library.lists.keep(&tile.id, draft, scan.descriptors, scan.ports, games.clone()) {
        media::fetch_ahead(app, &tile.id);
    }
    games
}

/// `None`: this tile has no library.
fn place(app: &App, tile: &Tile) -> Option<(PathBuf, Rules)> {
    if tile.is_app() {
        return None;
    }
    let folder = app.paths.resolve_data_path(tile.roms_path.as_deref()?)?;
    let extensions = tile.extensions.clone().unwrap_or_default();
    Some((folder, Rules { extensions, scan_dirs: tile.scan_dirs, ports_only: tile.ports_only }))
}

/// `None`: a file that is neither a script nor a command.
fn ask_port(app: &App, tile: &Tile, path: &Path) -> Option<PortAnswer> {
    let name = path.file_name()?.to_string_lossy().to_lowercase();
    let suffix = text::suffix(&name);
    let system = &app.machine.ports;
    if suffix != system.suffix() && suffix != MAME_COMMAND && !system.needs_permission(path) {
        return None;
    }
    Some(match ports::plan(app, tile, path) {
        Ok(Some(_)) => PortAnswer::Port,
        Ok(None) => PortAnswer::NoPort,
        Err(refusal) => {
            log::debug!("{}: not shown: {}", path.display(), refusal.words());
            PortAnswer::Refused
        }
    })
}

fn describe(shown: Shown, rules: &Rules, format: Option<LocalFormat>, shows_extension: bool) -> Game {
    let Shown { entry, size, is_folder, is_port } = shown;
    let written = format
        .filter(|_| rules.scan_dirs && !is_port)
        .and_then(|format| formats::description(format, &entry.path).remove("TITLE"))
        .map(|title| ids::one_line(&title))
        .filter(|title| !title.is_empty());
    // `Game 1.5` is a folder without an extension.
    let stem = if is_folder { &entry.name } else { text::stem(&entry.name) };
    let display_name = written.unwrap_or_else(|| names::without_tags(stem, "").trim().to_owned());
    let ext = match (is_port, is_folder) {
        _ if !shows_extension => String::new(),
        (true, _) => String::new(),
        (_, true) => "FOLDER".to_owned(),
        _ => text::suffix(&entry.name).trim_start_matches('.').to_uppercase(),
    };
    Game { filename: entry.name, display_name, path: entry.path, size: if is_folder { 0 } else { size }, ext }
}

/// The files of a disc the list does not show, in lower case, each with the one that stands for it: playtime
/// counted under an old name belongs to it. Empty where nothing can be hidden. Blocks.
pub fn shown_instead(app: &App, tile: &Tile) -> HashMap<String, String> {
    let Some((folder, rules)) = place(app, tile) else { return HashMap::new() };
    if rules.scan_dirs || rules.ports_only {
        return HashMap::new();
    }
    let Ok(entries) = scan::children(&folder) else { return HashMap::new() };
    if !discs::has_descriptor(&entries) {
        // Asked of every system at the start: most have no disc, and reading their games costs time.
        return HashMap::new();
    }
    let shown: Vec<String> = list(app, tile).iter().map(|game| game.filename.clone()).collect();
    discs::shown_instead(&entries, &shown)
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        time::{Duration, Instant},
    };

    use super::*;
    use crate::{library::games::Lists, server::testing::TestServer};

    fn tile(server: &TestServer, id: &str, files: &[&str]) -> Tile {
        let folder = server.app.paths.roots().data.join("emu").join(id);
        fs::create_dir_all(&folder).unwrap();
        for name in files {
            fs::write(folder.join(name), "game").unwrap();
        }
        serde_json::from_value(serde_json::json!({
            "id": id, "type": "emulator", "romsPath": format!("emu/{id}/"), "extensions": ["*.nes"]
        }))
        .unwrap()
    }

    fn names(server: &TestServer, tile: &Tile) -> Vec<String> {
        list(&server.app, tile).iter().map(|game| game.filename.clone()).collect()
    }

    // spec 02 R9, R11
    #[test]
    fn a_new_game_is_seen_by_the_next_listing_and_a_pulled_disk_has_none() {
        let server = TestServer::start();
        let nes = tile(&server, "nes", &["Meadow.nes"]);
        assert_eq!(names(&server, &nes), ["Meadow.nes"]);
        tile(&server, "nes", &["Tower (USA).nes"]);
        assert_eq!(names(&server, &nes), ["Meadow.nes", "Tower (USA).nes"]);
        fs::remove_dir_all(server.app.paths.roots().data.join("emu/nes")).unwrap();
        assert!(names(&server, &nes).is_empty());
    }

    // spec 02 R11
    #[test]
    fn an_unchanged_library_is_no_news_and_an_application_has_none() {
        let server = TestServer::start();
        let mut nes = tile(&server, "nes", &["Meadow.nes"]);
        let (lists, games) = (Lists::default(), list(&server.app, &nes));
        let is_news = |games: Arc<[Game]>| {
            let draft = Draft::new(String::new(), Path::new("absent"), true);
            lists.keep(&nes.id, draft, Vec::new(), Vec::new(), games)
        };
        assert!(is_news(games.clone()) && !is_news(games.clone()));
        lists.forget_all();
        assert!(!is_news(games) && is_news(Arc::default()));
        nes.kind = Some("app".to_owned());
        assert!(names(&server, &nes).is_empty());
    }

    // spec 02 R12
    #[test]
    fn a_game_is_named_and_shows_its_extension_where_its_system_does() {
        let shown = |name: &str, is_folder, is_port| Shown {
            entry: scan::Entry { name: name.to_owned(), path: PathBuf::from("/absent").join(name) },
            size: 4,
            is_folder,
            is_port,
        };
        for (game, shows_extension, name, ext) in [
            (shown("Meadow (USA) [!].nes", false, false), true, "Meadow", "NES"),
            (shown("Halo.url", false, false), false, "Halo", ""),
            (shown("Port.sh", false, true), true, "Port", ""),
            // Its end is no extension: it was shown as `Game 1`.
            (shown("Game 1.5", true, false), true, "Game 1.5", "FOLDER"),
        ] {
            let game = describe(game, &Rules::default(), None, shows_extension);
            assert_eq!((game.display_name.as_str(), game.ext.as_str()), (name, ext));
        }
    }

    /// The budgets are of `docs/architecture`: 20 ms for every game, three times that where many tests run.
    #[test]
    fn two_thousand_games_answer_within_their_budget() {
        let server = TestServer::start();
        let files: Vec<String> = (0..100).map(|number| format!("Game {number} (Europe).nes")).collect();
        let files: Vec<&str> = files.iter().map(String::as_str).collect();
        let tiles: Vec<Tile> =
            (0..20).map(|system| tile(&server, &format!("system{system}"), &files)).collect();
        // Younger, a folder says nothing of its next change.
        std::thread::sleep(Duration::from_millis(2100));
        let count = || tiles.iter().map(|tile| list(&server.app, tile).len()).sum::<usize>();
        assert_eq!(count(), 2000);
        // One quick time is the proof: the others say how busy this PC is.
        let is_quick = |limit: u64, work: &dyn Fn()| {
            (0..100).any(|_| {
                let start = Instant::now();
                work();
                start.elapsed() < Duration::from_millis(limit)
            })
        };
        assert!(is_quick(60, &|| {
            let games = library::grid::every_game(&server.app, &tiles);
            assert_eq!(serde_json::to_vec(&games).unwrap().is_empty(), games.is_empty());
        }));
        assert!(is_quick(15, &|| assert_eq!(count(), 2000)));
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_could_not_be_read_for_an_instant_is_read_again() {
        use std::os::unix::fs::PermissionsExt;
        let server = TestServer::start();
        let nes = tile(&server, "nes", &["Meadow.nes"]);
        let folder = server.app.paths.roots().data.join("emu/nes");
        std::thread::sleep(Duration::from_millis(2100));
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o000)).unwrap();
        assert!(names(&server, &nes).is_empty());
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(names(&server, &nes), ["Meadow.nes"]);
    }
}
