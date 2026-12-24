//! The pictures, clips and papers of a game on the disk: fetched the day something asks. Spec 03 §2.6.
//!
//! Everything here blocks, and runs under the lock of its game.

use std::{
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::Context;
use jiff::Timestamp;
use platform::files::replace_file;

use super::{
    content::{self, SUSPECT_BYTES},
    game::{Game, create_folder},
    manifest::{Manifest, Medium},
    scrape,
    sources::{launchbox, screenscraper},
    web::{self, Caller},
};
use crate::{
    App,
    foundation::{text, url::Url},
};

const LIMIT: Duration = Duration::from_secs(300);

/// The file, if it is there and is a real picture.
pub fn on_disk(game: &Game, app: &App, medium: &Medium) -> Option<PathBuf> {
    let path = medium.path(&game.folder(&app.paths))?;
    let length = path.metadata().ok().filter(fs::Metadata::is_file)?.len();
    (length >= SUSPECT_BYTES || !content::is_flat_plate(&path)).then_some(path)
}

/// `None`: the game has no such thing, or it did not come. The manifest says which.
pub fn fetch(app: &App, game: &Game, slug: &str) -> Option<PathBuf> {
    let folder = game.known_folder(&app.paths);
    let mut manifest = Manifest::read(&folder)?;
    let medium = manifest.media.get(slug).filter(|medium| !medium.blank)?.clone();
    if let Some(path) = on_disk(game, app, &medium) {
        return Some(path);
    }
    let is_plate = medium.path(&folder).is_some_and(|path| path.is_file());
    let mut fetched =
        if is_plate { Ok(Fetched::Plate) } else { download(app, &folder, slug, medium.url.as_deref()?) };
    let mut medium = medium;
    // A flat plate means "none": the other source may have a real one.
    if matches!(fetched, Ok(Fetched::Plate))
        && manifest.source != launchbox::NAME
        && let Some(offer) = scrape::other_offer(app, game, slug)
    {
        medium = Medium::to_come(&offer);
        fetched = download(app, &folder, slug, &offer.url);
    }
    let path = match fetched {
        Ok(Fetched::File(path, bytes)) => {
            medium.file = path.file_name().map(|name| name.to_string_lossy().into_owned());
            medium.bytes = Some(bytes);
            medium.deferred = false;
            medium.last_error = None;
            medium.at = None;
            Some(path)
        }
        Ok(Fetched::Plate) => {
            remove_others(&folder, slug, None);
            medium = Medium { blank: true, deferred: false, file: None, bytes: None, ..medium };
            None
        }
        Err(error) => {
            // The address stays: tried again at the next request, without a new scrape.
            log::info!("{slug} of {} did not come: {error:#}", game.name);
            medium = Medium { deferred: true, file: None, ..medium };
            medium.last_error = Some(format!("{error:#}"));
            medium.at = Some(text::utc_text(Timestamp::now()));
            None
        }
    };
    for former in ["pending", "failed"] {
        medium.others.remove(former);
    }
    manifest.media.insert(slug.to_owned(), medium);
    scrape::save(app, game, &manifest);
    path
}

/// Whether the sources only have a flat plate for it.
pub fn is_blank(app: &App, game: &Game, slug: &str) -> bool {
    let manifest = Manifest::read(&game.folder(&app.paths));
    manifest.is_some_and(|found| found.media.get(slug).is_some_and(|medium| medium.blank))
}

enum Fetched {
    File(PathBuf, u64),
    Plate,
}

fn download(app: &App, folder: &Path, slug: &str, url: &str) -> anyhow::Result<Fetched> {
    create_folder(&app.paths, folder)?;
    let part = folder.join(format!("{slug}.part"));
    let done = take(app, folder, slug, url, &part);
    if !matches!(done, Ok(Fetched::File(..))) {
        let _ = fs::remove_file(&part);
    }
    done
}

fn take(app: &App, folder: &Path, slug: &str, url: &str, part: &Path) -> anyhow::Result<Fetched> {
    let address = Url::new(url);
    let host = address.host();
    if host == "screenscraper.fr" || host.ends_with(".screenscraper.fr") {
        screenscraper::download(app, url, part)?;
    } else {
        web::to_file(app, &address, Caller::Scraper, LIMIT, web::MEDIA_BYTES, part)?;
    }
    let suffix = content::media_suffix(&content::head_of(part)?)
        .context("the answer is no picture, clip nor paper")?;
    if content::is_flat_plate(part) {
        return Ok(Fetched::Plate);
    }
    let bytes = part.metadata()?.len();
    let path = folder.join(format!("{slug}{suffix}"));
    replace_file(part, &path)?;
    remove_others(folder, slug, Some(&path));
    Ok(Fetched::File(path, bytes))
}

/// Files of this name with another suffix.
fn remove_others(folder: &Path, slug: &str, kept: Option<&Path>) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if text::stem(&entry.file_name().to_string_lossy()) == slug && Some(path.as_path()) != kept {
            let _ = fs::remove_file(path);
        }
    }
}

/// Deletes one file to make room, and leaves its address for the day it is wanted. Its size stays too: a clip
/// known to be too large is not fetched again. Gives the bytes freed.
pub fn drop_file(app: &App, folder: &Path, slug: &str) -> io::Result<u64> {
    let Some(mut manifest) = Manifest::read(folder) else { return Ok(0) };
    let Some(medium) = manifest.media.get_mut(slug) else { return Ok(0) };
    let Some(path) = medium.path(folder) else { return Ok(0) };
    let freed = path.metadata().map_or(0, |found| found.len());
    match fs::remove_file(&path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    if medium.has_url() {
        *medium = Medium { file: None, deferred: true, bytes: Some(freed), ..medium.clone() };
    } else {
        manifest.media.remove(slug);
    }
    manifest.write(&app.paths, folder)?;
    Ok(freed)
}

#[cfg(test)]
mod tests;
