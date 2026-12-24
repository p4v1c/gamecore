//! The clips the TV plays when nobody touches it: a few gigabytes, for the games people play. Spec 03 §2.10.

use std::{
    collections::{HashMap, HashSet},
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use jiff::Timestamp;
use serde::Serialize;
use tokio::time::sleep;

use super::{
    files,
    game::Game,
    manifest::Manifest,
    picks::{self, Key, Pick, Played},
    prefetch::{self, wait_for_screen},
    scrape, web,
};
use crate::{
    App,
    foundation::errors::Result,
    library,
    profiles::{self, Scope},
};

const START: Duration = Duration::from_secs(180);
const EVERY: Duration = Duration::from_secs(3 * 3600);
const LIST: Duration = Duration::from_secs(120);
const DEFAULT_CAP_GB: f64 = 5.0;
const CLIPS: [&str; 2] = ["video-normalized", "video"];
const STILLS: [&str; 2] = ["screenshot-gameplay", "screenshot-game-title"];
/// Enough for an evening.
const MOST_STILLS: usize = 40;

/// Size of every clip on the disk.
type Sizes = HashMap<PathBuf, u64>;

#[derive(Debug, Serialize)]
pub struct Playlist {
    videos: Vec<Item>,
    /// Scenes of games without a clip.
    stills: Vec<Item>,
}

#[derive(Debug, Serialize)]
struct Item {
    system_id: String,
    filename: String,
    display_name: String,
    system_name: String,
    last_played: Option<String>,
    media_type: &'static str,
    url: String,
}

pub async fn run(app: App) {
    sleep(START).await;
    loop {
        wait_for_screen(&app).await;
        if let Err(error) = sweep(&app).await {
            log::warn!("clips: {}", error.words());
        }
        sleep(EVERY).await;
    }
}

fn cap(app: &App) -> u64 {
    let gigabytes =
        app.config.standby_video_cap_gb.filter(|cap| cap.is_finite()).unwrap_or(DEFAULT_CAP_GB).max(0.0);
    (gigabytes * f64::from(1 << 30)) as u64
}

/// Every game, the most valuable first.
async fn ranked(app: &App) -> Result<Vec<Pick>> {
    let tiles = prefetch::emulator_tiles(app).await?;
    let app_ = app.clone();
    let read = move || {
        let mut played: HashMap<Key, Played> = HashMap::new();
        for row in profiles::playtime(&app_, Scope::Everybody)? {
            let key = (row.game.system_id.as_str().to_lowercase(), row.game.game_key);
            played.entry(key).or_default().add(row.total_secs, row.last_played);
        }
        let now = Timestamp::now();
        let mut picks = Vec::new();
        for tile in tiles {
            // An unplugged disk costs its own games only.
            let games = library::list(&app_, &tile.id).unwrap_or_else(|error| {
                log::info!("clips: {} is not read: {}", tile.id, error.words());
                Vec::new()
            });
            for listed in games {
                let game = Game::of(&app_, &tile, &listed.filename);
                let hours = played.get(&(game.system.clone(), game.name.clone()));
                picks.push(Pick {
                    folder: game.known_folder(&app_.paths),
                    display_name: listed.display_name,
                    last_played: hours.and_then(|hours| hours.last.clone()),
                    value: hours.map_or(0.0, |hours| hours.value(now)),
                    game,
                });
            }
        }
        picks::rank(&mut picks);
        Ok::<_, crate::foundation::Error>(picks)
    };
    app.workers.run("library", LIST, read).await
}

/// The first of `slugs` that is on the disk.
fn on_disk(manifest: &Manifest, folder: &Path, slugs: &[&'static str]) -> Option<&'static str> {
    slugs.iter().copied().find(|slug| {
        let medium = manifest.media.get(*slug).filter(|medium| !medium.blank);
        medium.and_then(|medium| medium.path(folder)).is_some_and(|path| path.is_file())
    })
}

/// Those of deleted games too.
fn clips_on_disk(media: &Path) -> Sizes {
    let inside = |folder: &Path| -> Vec<PathBuf> {
        std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()).collect()
    };
    let files = inside(media).into_iter().flat_map(|system| inside(&system)).flat_map(|game| inside(&game));
    files
        .filter(|path| {
            let is_whole = path.extension().is_some_and(|suffix| suffix != "tmp" && suffix != "part");
            is_whole && path.file_stem().is_some_and(|stem| CLIPS.iter().any(|clip| stem == *clip))
        })
        .filter_map(|path| Some((path.metadata().ok()?.len(), path)))
        .map(|(length, path)| (path, length))
        .collect()
}

/// What must go for the rest to fit. A clip of a game that is gone goes first.
fn to_evict(clips: &Sizes, ranks: &HashMap<PathBuf, usize>, cap: u64) -> Vec<PathBuf> {
    let rank =
        |path: &Path| path.parent().and_then(|folder| ranks.get(folder)).copied().unwrap_or(usize::MAX);
    let mut by_value: Vec<(&PathBuf, &u64)> = clips.iter().collect();
    by_value.sort_by_key(|(path, _)| (rank(path), *path));
    let mut kept = 0;
    let mut evicted = Vec::new();
    for (path, length) in by_value {
        if kept + length <= cap {
            kept += length;
        } else {
            evicted.push(path.clone());
        }
    }
    evicted
}

async fn evict(app: &App, clips: &mut Sizes, ranks: &HashMap<PathBuf, usize>) -> Result<Vec<PathBuf>> {
    let evicted = to_evict(clips, ranks, cap(app));
    for path in &evicted {
        let Some(folder) = path.parent().map(Path::to_owned) else { continue };
        let lock = app.media.lock_folder(&folder).await;
        let slug = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let app_ = app.clone();
        let clip = path.clone();
        let work = move || {
            let _lock = lock;
            files::drop_file(&app_, &folder, &slug)?;
            // One no manifest names.
            if clip.exists() { std::fs::remove_file(clip) } else { Ok(()) }
        };
        match app.workers.run("covers", LIST, work).await {
            Ok(()) => {}
            Err(error) => log::warn!("{} stays: {}", path.display(), error.words()),
        }
        clips.remove(path);
    }
    Ok(evicted)
}

async fn sweep(app: &App) -> Result<()> {
    fill(app, ranked(app).await?).await
}

/// Makes room, then downloads by value until the room is used. Never scrapes.
async fn fill(app: &App, picks: Vec<Pick>) -> Result<()> {
    let ranks: HashMap<PathBuf, usize> =
        picks.iter().enumerate().map(|(rank, pick)| (pick.folder.clone(), rank)).collect();
    let app_ = app.clone();
    let look = move || {
        let wanted = if scrape::sources(&app_).is_empty() { Vec::new() } else { wanted(picks) };
        Ok::<_, io::Error>((clips_on_disk(&app_.paths.media()), wanted))
    };
    let (mut clips, wanted) = app.workers.run("covers", LIST, look).await?;
    let mut evicted = evict(app, &mut clips, &ranks).await?.len();
    let mut fetched = 0;
    for (game, slug, known) in wanted {
        let used: u64 = clips.values().sum();
        if used >= cap(app) {
            break;
        }
        // Fetched once and found too large: a smaller one may fit.
        if used + known > cap(app) {
            continue;
        }
        wait_for_screen(app).await;
        let Some(path) = prefetch::fetch(app, &game, slug).await? else { continue };
        fetched += 1;
        clips.insert(path.clone(), path.metadata().map_or(0, |found| found.len()));
        let over = evict(app, &mut clips, &ranks).await?;
        evicted += over.len();
        if over.contains(&path) {
            break;
        }
    }
    if fetched + evicted > 0 {
        log::info!("clips: {fetched} fetched, {evicted} removed");
    }
    Ok(())
}

/// The clips known by name that are not on the disk, and their size when it is known.
fn wanted(picks: Vec<Pick>) -> Vec<(Game, &'static str, u64)> {
    let of_game = |pick: Pick| {
        let manifest = Manifest::read(&pick.folder)?;
        if on_disk(&manifest, &pick.folder, &CLIPS).is_some() {
            return None;
        }
        let (slug, medium) = CLIPS.iter().find_map(|slug| {
            let medium = manifest.media.get(*slug)?;
            (!medium.blank && medium.has_url()).then_some((*slug, medium))
        })?;
        Some((pick.game, slug, medium.bytes.unwrap_or(0)))
    };
    picks.into_iter().filter_map(of_game).collect()
}

pub async fn playlist(app: &App, favourites: HashSet<Key>) -> Result<Playlist> {
    playable(app, ranked(app).await?, favourites).await
}

/// Only what is on the disk.
async fn playable(app: &App, picks: Vec<Pick>, favourites: HashSet<Key>) -> Result<Playlist> {
    let read = move || {
        let (mut videos, mut stills) = (Vec::new(), Vec::new());
        for pick in picks {
            let Some(manifest) = Manifest::read(&pick.folder) else { continue };
            if let Some(slug) = on_disk(&manifest, &pick.folder, &CLIPS) {
                videos.push((pick, slug));
            } else if stills.len() < MOST_STILLS
                && let Some(slug) = on_disk(&manifest, &pick.folder, &STILLS)
            {
                stills.push((pick, slug));
            }
        }
        let drawn = |items| -> Vec<Item> {
            picks::shuffle(items, &favourites, picks::chance)
                .into_iter()
                .map(|(pick, slug)| item(pick, slug))
                .collect()
        };
        Ok::<_, io::Error>(Playlist { videos: drawn(videos), stills: drawn(stills) })
    };
    app.workers.run("covers", LIST, read).await
}

fn item(pick: Pick, slug: &'static str) -> Item {
    let Pick { game, display_name, last_played, .. } = pick;
    let (system, name) = (web::encoded_path(&game.system), web::encoded_path(&game.name));
    Item {
        url: format!("/api/media/{system}/{name}/media/{slug}"),
        system_name: if game.tile.label.is_empty() { game.tile.id.to_string() } else { game.tile.label },
        system_id: game.system,
        filename: game.name,
        display_name,
        last_played,
        media_type: slug,
    }
}

#[cfg(test)]
mod tests;
