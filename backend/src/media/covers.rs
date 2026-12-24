//! The one flat picture of a game, under `emu/covers`. Spec 03 §2.1.

use std::{
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use platform::files as disk;
use serde::{Deserialize, Serialize};
use tokio::sync::OwnedMutexGuard;

use super::{
    content::picture_suffix,
    encode, files,
    game::{Game, create_folder},
    manifest::has_unasked,
    matching::without_tags,
    scrape,
    sources::{disc_ids, libretro, steam, thegamesdb},
    web::Answer,
};
use crate::{
    App,
    foundation::{errors::Result, text, worker::Slow},
    library,
};

/// The first one is what a converted cover becomes. A player may drop any of them there.
const SUFFIXES: [&str; 3] = [".webp", ".png", ".jpg"];
const MISS: &str = ".miss";
/// A game nobody knows is asked about again after this long.
pub const REFUSAL_LIVES: Duration = Duration::from_secs(7 * 24 * 3600);
/// What can stand for a cover, the best first.
const FROM_MANIFEST: [&str; 6] =
    ["box-front", "box-scan", "box-3d", "mix-rbv2", "mix-rbv1", "screenshot-gameplay"];
/// What the libretro project and TheGamesDB answer for, in a `.miss`.
const NAMES: &str = "names";

const LOOK: Duration = Duration::from_secs(20);
const SEARCH: Duration = Duration::from_secs(600);
const ENCODE: Duration = Duration::from_secs(120);

/// Who said there is none. Empty in the oldest markers.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Miss {
    tiers_tried: Vec<String>,
}

/// The picture to serve, found now if need be: it may take minutes. `None`: there is none, or nobody could
/// be asked.
pub async fn cover(app: &App, game: Game, is_refresh: bool) -> Result<Option<PathBuf>> {
    // Two at once: the second waits, and reads what the first found.
    let lock = app.media.lock(&game).await;
    let paths = (app.clone(), game.clone());
    let known =
        app.workers.run("covers", LOOK, move || Ok::<_, io::Error>(known(&paths.0, &paths.1))).await?;
    if let (Some(known), false) = (known, is_refresh) {
        return Ok(known);
    }
    let search = (app.clone(), game);
    let found = app.workers.run_slow(Slow::Downloads, SEARCH, move || {
        let found = look_up(&search.0, &search.1, is_refresh);
        Ok::<_, io::Error>((found, lock))
    });
    match found.await? {
        (Some(path), lock) => keep(app, path, lock).await.map(Some),
        (None, _) => Ok(None),
    }
}

/// Re-encoded, one picture at a time: a large one takes 64 MB.
async fn keep(app: &App, path: PathBuf, lock: OwnedMutexGuard<()>) -> Result<PathBuf> {
    let encode = move || {
        let cover = encode::to_webp(&path);
        remove_misnamed(&cover);
        drop(lock);
        Ok::<_, io::Error>(cover)
    };
    app.workers.run_slow(Slow::Pictures, ENCODE, encode).await
}

/// `Some(None)`: looked for not long ago, and there is none. Outer `None`: it has to be looked for.
fn known(app: &App, game: &Game) -> Option<Option<PathBuf>> {
    if let Some(cover) = on_disk(app, game) {
        return Some(Some(cover));
    }
    let miss = game.cover(&app.paths, MISS);
    let written = miss.metadata().ok()?.modified().ok()?;
    let is_young = SystemTime::now().duration_since(written).is_ok_and(|age| age < REFUSAL_LIVES);
    let told: Miss = disk::read_shared(&miss)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    (is_young && !has_unasked(&told.tiers_tried, &sources(app, game))).then_some(None)
}

fn on_disk(app: &App, game: &Game) -> Option<PathBuf> {
    SUFFIXES.iter().map(|suffix| game.cover(&app.paths, suffix)).find(|path| path.is_file())
}

fn sources(app: &App, game: &Game) -> Vec<&'static str> {
    let mut sources = if scrape::can_ask(app, game) { scrape::sources(app) } else { Vec::new() };
    if thegamesdb::is_configured(app, game.scraper().tgdb_id) {
        sources.push(thegamesdb::NAME);
    }
    sources
}

/// Goes through the sources, the surest first. One that cannot be asked leaves no trace of the search: the
/// first start of a console has no network yet. Blocks.
fn look_up(app: &App, game: &Game, is_refresh: bool) -> Option<PathBuf> {
    if !is_refresh && let Some(path) = from_flat_folder(app, game) {
        return Some(path);
    }
    let mut search = Search { app, game, tried: Vec::new(), is_unreachable: false };
    let found = search.run(is_refresh);
    let kept = found.and_then(|bytes| match save(app, game, &bytes) {
        Ok(path) => Some(path),
        Err(error) => {
            log::warn!("the cover of {} is not kept: {error}", game.name);
            search.is_unreachable = true;
            None
        }
    });
    // A search that finds nothing leaves the picture that was there.
    let kept = kept.or_else(|| on_disk(app, game));
    if kept.is_none() && !search.is_unreachable {
        write_miss(app, game, search.tried);
    }
    kept
}

/// `emu/covers/<game>.png`, before the systems had their folders.
fn from_flat_folder(app: &App, game: &Game) -> Option<PathBuf> {
    let former = app.paths.covers().join(format!("{}.png", game.stem()));
    if !former.is_file() {
        return None;
    }
    let path = game.cover(&app.paths, ".png");
    let moved = create_folder(&app.paths, path.parent()?).and_then(|()| disk::replace_file(&former, &path));
    moved.is_ok().then_some(path)
}

struct Search<'a> {
    app: &'a App,
    game: &'a Game,
    tried: Vec<String>,
    is_unreachable: bool,
}

impl Search<'_> {
    fn run(&mut self, is_refresh: bool) -> Option<Vec<u8>> {
        let (app, game) = (self.app, self.game);
        let scraper = game.scraper();
        if let Some(rom) = &game.rom
            && let Some(icon) = library::icon(app, &game.tile, rom)
        {
            return Some(icon);
        }
        // Before the scrapers for a PC game: they only have its title, and two games may share it.
        if scraper.steam_store
            && let Some(rom) = &game.rom
            && let Some(bytes) = self.ask(None, steam::cover(app, rom))
        {
            return Some(bytes);
        }
        if let Some(bytes) = self.ask_manifest(is_refresh) {
            return Some(bytes);
        }
        if let Some((kind, id)) = self.disc_id()
            && let Some(bytes) = self.ask(None, disc_ids::cover(app, &kind, &id))
        {
            return Some(bytes);
        }
        if let Some(bytes) = self.ask(Some(NAMES), libretro::cover(app, &scraper.libretro, game.stem())) {
            return Some(bytes);
        }
        let console = scraper.tgdb_id.filter(|id| thegamesdb::is_configured(app, Some(*id)))?;
        let plain = without_tags(game.stem());
        let title = if plain.is_empty() { game.stem() } else { &plain };
        self.ask(Some(thegamesdb::NAME), thegamesdb::cover(app, console, title))
    }

    /// `source` is noted when it answers, so that one added later does not inherit its refusal.
    fn ask(&mut self, source: Option<&str>, answer: Answer<Vec<u8>>) -> Option<Vec<u8>> {
        match answer {
            Ok(found) => {
                self.tried.extend(source.map(str::to_owned));
                found
            }
            Err(unreachable) => {
                log::info!("the cover of {}: {unreachable}", self.game.name);
                self.is_unreachable = true;
                None
            }
        }
    }

    fn ask_manifest(&mut self, is_refresh: bool) -> Option<Vec<u8>> {
        let manifest = scrape::manifest(self.app, self.game, is_refresh)?;
        if !manifest.found {
            self.is_unreachable |= manifest.unreachable;
            self.tried.extend(manifest.tiers_tried);
            return None;
        }
        self.tried.extend(scrape::sources(self.app).into_iter().map(str::to_owned));
        for slug in FROM_MANIFEST.iter().filter(|slug| manifest.media.contains_key(**slug)) {
            let Some(path) = files::fetch(self.app, self.game, slug) else {
                // Listed, so it exists: a download that failed is no "none".
                self.is_unreachable |= !files::is_blank(self.app, self.game, slug);
                continue;
            };
            if let Ok(bytes) = disk::read_shared(&path)
                && picture_suffix(&bytes).is_some_and(|suffix| SUFFIXES.contains(&suffix))
            {
                return Some(bytes);
            }
        }
        None
    }

    fn disc_id(&self) -> Option<(String, String)> {
        let media = self.game.pack.as_ref()?.local_media.as_ref()?;
        let kind = media.disc_tag.clone().unwrap_or_else(|| format!("{:?}", media.format).to_lowercase());
        let serial = library::ids(self.app, &self.game.tile, self.game.rom.as_ref()?).serial?;
        Some((kind, serial))
    }
}

/// Written before the others are removed: a refresh never leaves the game without its picture.
fn save(app: &App, game: &Game, bytes: &[u8]) -> io::Result<PathBuf> {
    let suffix = picture_suffix(bytes).filter(|suffix| SUFFIXES.contains(suffix));
    let suffix = suffix.ok_or_else(|| io::Error::other("not a picture a page can draw"))?;
    let path = game.cover(&app.paths, suffix);
    if let Some(folder) = path.parent() {
        create_folder(&app.paths, folder)?;
    }
    disk::write_atomically(&path, bytes)?;
    for other in SUFFIXES.iter().chain([&MISS]).filter(|other| **other != suffix) {
        let _ = fs::remove_file(game.cover(&app.paths, other));
    }
    Ok(path)
}

fn write_miss(app: &App, game: &Game, mut tried: Vec<String>) {
    tried.sort();
    tried.dedup();
    let miss = game.cover(&app.paths, MISS);
    let written = miss
        .parent()
        .map_or(Ok(()), |folder| create_folder(&app.paths, folder))
        .and_then(|()| disk::write_atomically(&miss, &serde_json::to_vec(&Miss { tiers_tried: tried })?));
    if let Err(error) = written {
        log::warn!("{}: {error}", miss.display());
    }
}

/// Up to v0.1.10 a name was cut at its last dot: this same picture may still be under the name of another
/// game of the series, which would keep it for good.
fn remove_misnamed(cover: &Path) {
    let Some(name) = cover.file_name().map(|name| name.to_string_lossy().into_owned()) else { return };
    let (stem, suffix) = (text::stem(&name), text::suffix(&name));
    let cut = cover.with_file_name(format!("{}{suffix}", text::stem(stem)));
    if cut != cover && cut.is_file() && is_same_content(&cut, cover) {
        let _ = fs::remove_file(cut);
    }
}

fn is_same_content(a: &Path, b: &Path) -> bool {
    let length = |path: &Path| path.metadata().map(|found| found.len()).ok();
    length(a) == length(b) && matches!((fs::read(a), fs::read(b)), (Ok(a), Ok(b)) if a == b)
}

#[cfg(test)]
mod tests;
