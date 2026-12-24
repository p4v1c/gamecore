//! Which games the TV shows by itself: the ones people play. Spec 03 §2.10.

use std::{
    cmp::Ordering,
    collections::{HashMap, HashSet},
    hash::{BuildHasher, Hasher, RandomState},
    path::PathBuf,
};

use jiff::{Timestamp, civil::DateTime, tz::TimeZone};
use sha1::{Digest, Sha1};

use super::game::Game;

/// Fifty hours played or a game played today are worth the same.
const MOST_HOURS: f64 = 50.0;
const RECENT_DAYS: f64 = 30.0;
const POINTS: f64 = 10.0;

/// A game of the library, and what it is worth to the players of this console.
#[derive(Debug, Clone)]
pub struct Pick {
    pub game: Game,
    pub display_name: String,
    /// Where its media are.
    pub folder: PathBuf,
    pub last_played: Option<String>,
    pub value: f64,
}

/// By system in lower case and name.
pub type Key = (String, String);

/// The hours of everybody, added up.
#[derive(Debug, Clone, Default)]
pub struct Played {
    pub seconds: u64,
    pub last: Option<String>,
}

impl Played {
    pub fn value(&self, now: Timestamp) -> f64 {
        let hours = (self.seconds as f64 / 3600.0).min(MOST_HOURS);
        let days = self
            .last
            .as_deref()
            .and_then(moment)
            .map(|at| (now.as_second() - at.as_second()).max(0) as f64 / 86400.0);
        let recent = days.map_or(0.0, |days| (RECENT_DAYS - days).max(0.0));
        hours / MOST_HOURS * POINTS + recent / RECENT_DAYS * POINTS
    }

    pub fn add(&mut self, seconds: u64, last: Option<String>) {
        self.seconds += seconds;
        self.last = self.last.take().max(last);
    }
}

/// Without an offset it is the time of the clock on the wall.
fn moment(written: &str) -> Option<Timestamp> {
    let on_wall = || TimeZone::system().to_timestamp(written.parse::<DateTime>().ok()?).ok();
    written.parse().ok().or_else(on_wall)
}

/// The most valuable first. The games nobody played follow in an order that is fixed and mixes the consoles.
pub fn rank(picks: &mut [Pick]) {
    let mixed =
        |pick: &Pick| -> [u8; 20] { Sha1::digest(format!("{}/{}", pick.game.system, pick.game.name)).into() };
    let order: HashMap<Key, [u8; 20]> = picks.iter().map(|pick| (key(pick), mixed(pick))).collect();
    picks.sort_by(|a, b| {
        let by_value = b.value.partial_cmp(&a.value).unwrap_or(Ordering::Equal);
        by_value.then_with(|| order.get(&key(a)).cmp(&order.get(&key(b))))
    });
}

pub fn key(pick: &Pick) -> Key {
    (pick.game.system.clone(), pick.game.name.clone())
}

/// By chance, where a valuable game tends to come early and a favourite twice as much. `draw` gives numbers
/// from 0 to 1.
pub fn shuffle<T>(
    items: Vec<(Pick, T)>,
    favourites: &HashSet<Key>,
    mut draw: impl FnMut() -> f64,
) -> Vec<(Pick, T)> {
    let mut drawn: Vec<(f64, (Pick, T))> = items
        .into_iter()
        .map(|item| {
            let weight = 1.0 + item.0.value;
            let weight = if favourites.contains(&key(&item.0)) { weight * 2.0 } else { weight };
            (draw().max(1e-12).ln() / weight, item)
        })
        .collect();
    drawn.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(Ordering::Equal));
    drawn.into_iter().map(|(_, item)| item).collect()
}

/// Good enough for the order of films: the seeds the standard library draws for its maps.
pub fn chance() -> f64 {
    RandomState::new().build_hasher().finish() as f64 / u64::MAX as f64
}
