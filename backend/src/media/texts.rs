//! What a game is about, under `emu/metadata`: the object `/api/metadata` answers. Spec 03 §2.7, §5.3.

use std::{
    io,
    time::{Duration, SystemTime},
};

use platform::files;
use serde_json::{Value, json};

use super::{
    covers::REFUSAL_LIVES,
    game::{Game, create_folder},
    manifest::{Manifest, at, has_unasked},
    matching, scrape,
    sources::{launchbox, screenscraper, thegamesdb},
};
use crate::{
    App,
    foundation::{errors::Result, worker::Slow},
    library,
};

const LOOK: Duration = Duration::from_secs(20);
const SEARCH: Duration = Duration::from_secs(600);

pub async fn text(app: &App, game: Game) -> Result<Option<Value>> {
    let lock = app.media.lock(&game).await;
    let look = (app.clone(), game.clone());
    let known = app.workers.run("covers", LOOK, move || Ok::<_, io::Error>(known(&look.0, &look.1))).await?;
    if let Some(known) = known {
        return Ok(known);
    }
    let app_ = app.clone();
    let search = move || {
        let _lock = lock;
        Ok::<_, io::Error>(look_up(&app_, &game))
    };
    app.workers.run_slow(Slow::Downloads, SEARCH, search).await
}

fn sources(app: &App, game: &Game) -> Vec<&'static str> {
    let mut sources = if scrape::can_ask(app, game) { scrape::sources(app) } else { Vec::new() };
    if thegamesdb::is_configured(app, game.scraper().tgdb_id) {
        sources.push(thegamesdb::NAME);
    }
    sources
}

/// `Some(None)`: nobody knew it not long ago. Outer `None`: it has to be looked for.
fn known(app: &App, game: &Game) -> Option<Option<Value>> {
    let path = game.text_file(&app.paths);
    let kept: Value = serde_json::from_slice(&files::read_shared(&path).ok()?).ok()?;
    if at(&kept, "/found") == true {
        return is_current(app, game, &kept).then_some(Some(kept));
    }
    let written = path.metadata().ok()?.modified().ok()?;
    let is_young = SystemTime::now().duration_since(written).is_ok_and(|age| age < REFUSAL_LIVES);
    let tried: Vec<String> = serde_json::from_value(at(&kept, "/tiers_tried").clone()).unwrap_or_default();
    (is_young && !has_unasked(&tried, &sources(app, game))).then_some(None)
}

/// A text in another language is asked again; TheGamesDB has English only. One without a source is older
/// than the manifests, which may know better: looked at once, for every new one says its source.
fn is_current(app: &App, game: &Game, kept: &Value) -> bool {
    match at(kept, "/source").as_str() {
        Some(screenscraper::NAME | launchbox::NAME) => {
            at(kept, "/lang").as_str() == app.config.scraper_languages.first().map(String::as_str)
        }
        Some(_) => true,
        None => !scrape::can_ask(app, game),
    }
}

/// Blocks.
fn look_up(app: &App, game: &Game) -> Option<Value> {
    let mut tried = Vec::new();
    let mut is_unreachable = false;
    if let Some(manifest) = scrape::manifest(app, game, false) {
        if manifest.found {
            let text = from_manifest(&manifest);
            save(app, game, &text);
            return Some(text);
        }
        is_unreachable = manifest.unreachable;
        tried.extend(manifest.tiers_tried);
    }
    if let Some(console) = game.scraper().tgdb_id.filter(|id| thegamesdb::is_configured(app, Some(*id))) {
        match thegamesdb::text(app, console, &search_name(app, game)) {
            Ok(Some(found)) => {
                let text = json!({
                    "found": true, "title": found.title, "description": found.description,
                    "year": found.year, "genres": found.genres, "players": found.players,
                    "rating": found.rating, "source": thegamesdb::NAME,
                });
                save(app, game, &text);
                return Some(text);
            }
            Ok(None) => tried.push(thegamesdb::NAME.to_owned()),
            Err(unreachable) => {
                log::info!("the text of {}: {unreachable}", game.name);
                is_unreachable = true;
            }
        }
    }
    // Nobody asked is no answer either.
    if !is_unreachable && !tried.is_empty() {
        tried.sort();
        save(app, game, &json!({"found": false, "tiers_tried": tried}));
    }
    // A former text is better than none while the network is away.
    let kept: Option<Value> = files::read_shared(&game.text_file(&app.paths))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok());
    kept.filter(|kept| at(kept, "/found") == true)
}

fn search_name(app: &App, game: &Game) -> String {
    let own = game.rom.as_deref().and_then(|rom| library::ids(app, &game.tile, rom).search_title);
    own.unwrap_or_else(|| {
        let plain = matching::without_tags(game.stem());
        if plain.is_empty() { game.stem().to_owned() } else { plain }
    })
}

fn save(app: &App, game: &Game, text: &Value) {
    let path = game.text_file(&app.paths);
    let written = path
        .parent()
        .map_or(Ok(()), |folder| create_folder(&app.paths, folder))
        .and_then(|()| files::write_atomically(&path, text.to_string().as_bytes()));
    if let Err(error) = written {
        log::warn!("the text of {} is not kept: {error}", game.name);
    }
}

/// The first seven keys have the meaning and the type every theme reads: `rating` is the age, `score` the
/// note.
pub fn from_manifest(manifest: &Manifest) -> Value {
    let meta = &manifest.meta;
    let age = if meta.esrb.is_empty() { meta.classifications.get("PEGI") } else { Some(&meta.esrb) };
    json!({
        "found": true,
        "title": meta.title,
        "description": meta.description,
        "year": meta.year,
        "genres": meta.genres,
        "players": players(&meta.players),
        "rating": age.cloned().unwrap_or_default(),
        "source": manifest.source,
        "lang": manifest.lang,
        "developer": meta.developer,
        "publisher": meta.publisher,
        "released": meta.released,
        "players_label": meta.players,
        "score": meta.rating,
        "score_count": meta.rating_count,
        "classifications": meta.classifications,
        "platform": meta.platform,
        "requirements": meta.requirements,
    })
}

/// The largest number: `1-4` and `4+` are 4. 0 when nobody says.
fn players(label: &str) -> u64 {
    let numbers = label.split(|letter: char| !letter.is_ascii_digit());
    numbers.filter_map(|number| number.parse().ok()).max().unwrap_or(0)
}

#[cfg(test)]
mod tests;
