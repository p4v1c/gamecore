//! One game's manifest: from the disk, else from ScreenScraper, else from the LaunchBox index. Spec 03 §2.3.
//!
//! Everything here blocks, and runs under the lock of its game.

use std::collections::BTreeMap;

use jiff::Timestamp;
use serde_json::{Value, json};

use super::{
    game::{Game, folder_name},
    manifest::{Manifest, Medium},
    matching,
    sources::{Hit, Offer, Question, launchbox, screenscraper, steam, thegamesdb},
};
use crate::{App, foundation::text, library};

/// Under this a likeness in LaunchBox is another game.
const CUTOFF: f64 = 0.72;
/// It has every game of a console, not every PC game: near "Space Ape" there is "Space Ace".
const PC_CUTOFF: f64 = 1.0;

/// The sources of manifests that can answer now.
pub fn sources(app: &App) -> Vec<&'static str> {
    let mut sources = Vec::new();
    if screenscraper::is_configured(app) {
        sources.push(screenscraper::NAME);
    }
    if launchbox::is_ready(app) {
        sources.push(launchbox::NAME);
    }
    sources
}

/// Whether a manifest may exist at all for this game.
pub fn can_ask(app: &App, game: &Game) -> bool {
    matching::refusal(&game.name).is_none() && !sources(app).is_empty()
}

/// All that may know this game: TheGamesDB has covers and texts, and no manifest.
pub fn sources_of(app: &App, game: &Game) -> Vec<&'static str> {
    let mut sources = if can_ask(app, game) { sources(app) } else { Vec::new() };
    if thegamesdb::is_configured(app, game.scraper().tgdb_id) {
        sources.push(thegamesdb::NAME);
    }
    sources
}

/// `None`: no source, or not a game. One that is not found may be `unreachable`: then nobody knows.
pub fn manifest(app: &App, game: &Game, is_refresh: bool) -> Option<Manifest> {
    if !can_ask(app, game) {
        return None;
    }
    let folder = game.known_folder(&app.paths);
    let known = Manifest::read(&folder);
    let language = first_language(app);
    let mut manifest = match known {
        Some(known) if !is_refresh && known.is_complete(&folder, language, &sources(app)) => {
            Manifest { cached: true, ..known }
        }
        known => ask(app, game, known, is_refresh),
    };
    if manifest.found && manifest.steam.is_none() && game.scraper().steam_store {
        add_requirements(app, game, &mut manifest);
    }
    Some(manifest)
}

fn first_language(app: &App) -> &str {
    app.config.scraper_languages.first().map_or("en", String::as_str)
}

pub fn save(app: &App, game: &Game, manifest: &Manifest) {
    let content = Manifest { cached: false, ..manifest.clone() };
    if let Err(error) = content.write(&app.paths, &game.folder(&app.paths)) {
        log::warn!("the manifest of {} is not kept: {error}", game.name);
    }
}

fn ask(app: &App, game: &Game, known: Option<Manifest>, is_refresh: bool) -> Manifest {
    let (question, mut parsed, has_consoles) = question(app, game);
    let mut tried = Vec::new();
    let mut notes = Vec::new();
    let mut is_unreachable = false;
    let mut hit: Option<Hit> = None;
    for source in sources(app) {
        let answer = if source == screenscraper::NAME {
            let hashes = game.rom.as_deref().and_then(screenscraper::hashes_of);
            screenscraper::search(app, &question, hashes.as_ref(), has_consoles)
        } else {
            launchbox::search(app, &question)
        };
        match answer {
            Ok(found) => {
                tried.push(source.to_owned());
                if found.is_some() {
                    hit = found;
                    break;
                }
                notes.push(format!("{source}: game not in the database"));
            }
            Err(unreachable) => {
                is_unreachable = true;
                notes.push(format!("{source}: {unreachable}"));
            }
        }
    }
    let base = Manifest {
        system: game.system.clone(),
        filename: game.target(),
        key: folder_name(&game.name),
        tiers_tried: tried,
        parsed: parsed.take(),
        ..Manifest::default()
    };
    let now = text::utc_text(Timestamp::now());
    let Some(hit) = hit else {
        if !is_unreachable {
            let refused = Manifest { notes, negative_at: Some(now), ..base };
            save(app, game, &refused);
            return refused;
        }
        // Nobody could be asked: what is known stays, on the disk and on the screen.
        return match known.filter(|known| known.found) {
            Some(mut known) => {
                known.notes.extend(notes);
                Manifest { cached: true, ..known }
            }
            None => Manifest { notes, unreachable: true, negative_at: Some(now), ..base },
        };
    };
    let folder = game.folder(&app.paths);
    let mut media: BTreeMap<String, Medium> =
        hit.media.into_iter().map(|offer| (offer.slug.clone(), Medium::to_come(&offer))).collect();
    if let Some(known) = known.filter(|_| !is_refresh) {
        let is_kept =
            |medium: &Medium| medium.blank || medium.path(&folder).is_some_and(|path| path.is_file());
        media.extend(known.media.into_iter().filter(|(_, medium)| is_kept(medium)));
    }
    let manifest = Manifest {
        found: true,
        source: hit.source.to_owned(),
        matched_by: hit.matched_by,
        game_id: hit.game_id,
        scraped_at: now,
        lang: first_language(app).to_owned(),
        meta: hit.meta,
        notes,
        media,
        tiers_tried: Vec::new(),
        ..base
    };
    save(app, game, &manifest);
    manifest
}

impl Medium {
    pub fn to_come(offer: &Offer) -> Self {
        Self {
            deferred: true,
            url: Some(offer.url.clone()),
            region: offer.region.clone(),
            category: offer.category.to_owned(),
            kind: offer.kind.to_owned(),
            ss_type: offer.ss_type.clone(),
            ..Self::default()
        }
    }
}

/// What to ask, the same as the manifest shows it, and whether the list of consoles is there.
fn question(app: &App, game: &Game) -> (Question, Value, bool) {
    let parsed = matching::parse(&game.target());
    let consoles = if screenscraper::is_configured(app) {
        screenscraper::consoles_for(app, game)
    } else {
        Default::default()
    };
    let scraper = game.scraper();
    let mut platforms = scraper.launchbox.clone();
    if platforms.is_empty() {
        // Without a pack that says it: the console ScreenScraper found, the tile, then the extension.
        let others = [Some(game.system.clone())].into_iter().chain(parsed.systems.iter().cloned().map(Some));
        for name in [consoles.launchbox.clone()].into_iter().chain(others).flatten() {
            if !platforms.contains(&name) {
                platforms.push(name);
            }
        }
    }
    // A folder says its title in its own file; the name of the folder is often a serial.
    let folder = game.rom.as_deref().filter(|rom| rom.is_dir());
    let own = folder.map(|folder| library::ids(app, &game.tile, folder)).unwrap_or_default();
    let mut shown = json!(parsed);
    if let Some(fields) = shown.as_object_mut() {
        fields.insert("systems".into(), json!(platforms));
        fields.insert("ss_candidates".into(), json!(consoles.ids));
        if let Some(title) = &own.search_title {
            fields.insert("title".into(), json!(title));
            fields.insert("romnom".into(), json!(title));
            fields.insert("serial".into(), json!(own.serial));
            fields.insert("identified_by".into(), json!("PARAM.SFO"));
        }
    }
    let question = Question {
        parsed,
        name: own.search_title.clone().unwrap_or_else(|| game.name.clone()),
        own_title: own.search_title,
        consoles: consoles.ids,
        platforms,
        cutoff: if scraper.steam_store { PC_CUTOFF } else { CUTOFF },
    };
    (question, shown, !consoles.is_list_empty)
}

/// A picture LaunchBox has for this game, when ScreenScraper has none that is real.
pub fn other_offer(app: &App, game: &Game, slug: &str) -> Option<Offer> {
    let hit = launchbox::search(app, &question(app, game).0).ok()??;
    hit.media.into_iter().find(|offer| offer.slug == slug)
}

/// Once for each scrape, a game the store does not know included.
fn add_requirements(app: &App, game: &Game, manifest: &mut Manifest) {
    let title = if manifest.meta.title.is_empty() {
        matching::parse(&game.name).title
    } else {
        manifest.meta.title.clone()
    };
    let asked = steam::find(app, &title).and_then(|id| {
        let needed = id.map(|id| steam::requirements(app, id)).transpose()?;
        Ok((id, needed.unwrap_or_default()))
    });
    match asked {
        Ok((id, needed)) => {
            manifest.meta.requirements = needed;
            manifest.steam = Some(json!({"appid": id, "checked_at": text::utc_text(Timestamp::now())}));
            save(app, game, manifest);
        }
        Err(unreachable) => log::info!("the Steam store was not asked about {title}: {unreachable}"),
    }
}

#[cfg(test)]
mod tests;
