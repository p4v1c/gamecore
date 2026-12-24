//! TheGamesDB: a cover and a text for one game, with a key. Spec 03 §3.4.

use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
};

use serde_json::Value;

use crate::{
    App,
    foundation::url::Url,
    media::{
        content::picture_suffix,
        manifest::{at, taken, text_of},
        matching,
        web::{self, Answer, Caller, Unreachable},
    },
};

pub const NAME: &str = "thegamesdb";
const API: &str = "https://api.thegamesdb.net/v1/";
const PICTURES: &str = "https://cdn.thegamesdb.net/images/medium/";

/// The names of the genres, asked once.
#[derive(Default)]
pub struct Genres(Mutex<HashMap<String, String>>);

/// What it knows in words.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Text {
    pub title: String,
    pub description: String,
    pub year: String,
    pub genres: Vec<String>,
    pub players: u64,
    /// The age rating.
    pub rating: String,
}

pub fn is_configured(app: &App, console: Option<u32>) -> bool {
    console.is_some() && !app.config.the_games_db_key.is_empty()
}

fn ask(app: &App, call: &str, fields: &[(&str, &str)]) -> Result<Value, Unreachable> {
    let key = [("apikey", app.config.the_games_db_key.reveal())];
    let url = format!("{API}{call}?{}", web::query(key.into_iter().chain(fields.iter().copied())));
    web::json(app, &Url::new(url), Caller::GameCore)
}

/// The first of its answers that is this game: it finds "FIFA 23" for "FIFA 22". `title` has no tags: they
/// look for it inside theirs.
fn find(app: &App, console: u32, title: &str, fields: &str) -> Answer<Value> {
    let console = console.to_string();
    let query = [("name", title), ("filter[platform]", &console), ("fields", fields)];
    let mut answer = ask(app, "Games/ByGameName", &query)?;
    let Value::Array(games) = taken(&mut answer, "/data/games") else { return Ok(None) };
    Ok(games.into_iter().find(|game| matching::is_same_game(title, &text_of(at(game, "/game_title")))))
}

pub fn cover(app: &App, console: u32, title: &str) -> Answer<Vec<u8>> {
    let Some(game) = find(app, console, title, "game_title")? else { return Ok(None) };
    let id = text_of(at(&game, "/id"));
    let answer = ask(app, "Games/Images", &[("games_id", &id), ("filter[type]", "boxart")])?;
    let Some(images) = at(&answer, &format!("/data/images/{id}")).as_array() else { return Ok(None) };
    let front = images.iter().find(|image| at(image, "/side") == "front").or(images.first());
    let Some(file) = front.map(|image| text_of(at(image, "/filename"))).filter(|file| !file.is_empty())
    else {
        return Ok(None);
    };
    let url = Url::new(format!("{PICTURES}{}", web::encoded_path(&file)));
    Ok(web::page(app, &url, Caller::GameCore)?.filter(|bytes| picture_suffix(bytes).is_some()))
}

pub fn text(app: &App, console: u32, title: &str) -> Answer<Text> {
    let Some(game) = find(app, console, title, "overview,players,rating,genres")? else { return Ok(None) };
    let genres = at(&game, "/genres").as_array().cloned().unwrap_or_default();
    let names = if genres.is_empty() { HashMap::new() } else { genre_names(app) };
    Ok(Some(Text {
        title: text_of(at(&game, "/game_title")),
        description: text_of(at(&game, "/overview")),
        year: text_of(at(&game, "/release_date")).chars().take(4).collect(),
        genres: genres.iter().filter_map(|id| names.get(&text_of(id)).cloned()).collect(),
        players: text_of(at(&game, "/players")).parse().unwrap_or(0),
        rating: text_of(at(&game, "/rating")),
    }))
}

/// Nothing when they do not come: a text without genres is still a text.
fn genre_names(app: &App) -> HashMap<String, String> {
    let mut kept = app.media.genres.0.lock().unwrap_or_else(PoisonError::into_inner);
    if kept.is_empty()
        && let Ok(answer) = ask(app, "Genres", &[])
        && let Some(genres) = at(&answer, "/data/genres").as_object()
    {
        *kept = genres.iter().map(|(id, genre)| (id.clone(), text_of(at(genre, "/name")))).collect();
    }
    kept.clone()
}
