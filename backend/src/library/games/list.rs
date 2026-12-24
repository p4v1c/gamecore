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
    foundation::{PackId, text},
    library::{
        Game,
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
    let pack = PackId::parse(&tile.id.as_str().to_lowercase()).and_then(|id| packs::pack(app, &id));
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
    let scan = scan::scan(&folder, &rules, ask_port).unwrap_or_else(|error| {
        log::debug!("{}: {error}", folder.display());
        scan::Scan { shown: Vec::new(), descriptors: Vec::new(), ports: Vec::new() }
    });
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
    Game { filename: entry.name, display_name, path: entry.path, size, ext }
}

/// The files of a disc the list does not show, in lower case, each with the one that stands for it: playtime
/// counted under an old name belongs to it. Empty where nothing can be hidden. Blocks.
pub fn shown_instead(app: &App, tile: &Tile) -> HashMap<String, String> {
    let Some((folder, rules)) = place(app, tile) else { return HashMap::new() };
    if rules.scan_dirs || rules.ports_only {
        return HashMap::new();
    }
    let Ok(entries) = scan::children(&folder) else { return HashMap::new() };
    let shown: Vec<String> = list(app, tile).iter().map(|game| game.filename.clone()).collect();
    discs::shown_instead(&entries, &shown)
}
