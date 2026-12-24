//! Where covers, texts and media come from: one file for a source, so that a change of address is a change
//! of one file. Spec 03 §3.

pub mod disc_ids;
pub mod launchbox;
pub mod libretro;
pub mod screenscraper;
pub mod steam;
pub mod thegamesdb;

use super::{manifest::Meta, matching::ParsedName};

/// What is asked about one game.
#[derive(Debug, Clone, Default)]
pub struct Question {
    pub parsed: ParsedName,
    /// What the game calls itself, when it is a folder: the name of the folder says little.
    pub own_title: Option<String>,
    /// The name of the file, else that title. Sent to ScreenScraper.
    pub name: String,
    /// Consoles of ScreenScraper it may be of, the likeliest first.
    pub consoles: Vec<u32>,
    /// Names LaunchBox files its console under, the best first.
    pub platforms: Vec<String>,
    /// Under this a likeness in LaunchBox is another game.
    pub cutoff: f64,
}

impl Question {
    pub fn title(&self) -> &str {
        self.own_title.as_deref().unwrap_or(&self.parsed.title)
    }
}

/// What a source knows about it.
#[derive(Debug, Clone, Default)]
pub struct Hit {
    pub source: &'static str,
    pub game_id: serde_json::Value,
    pub matched_by: String,
    pub meta: Meta,
    pub media: Vec<Offer>,
}

/// One picture, clip or paper a source has. Its address holds no key.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Offer {
    pub slug: String,
    pub url: String,
    pub region: String,
    pub category: &'static str,
    pub kind: &'static str,
    pub ss_type: String,
}

/// The year in a date of any form.
fn year_of(date: &str) -> String {
    let digits = |from: usize| {
        date.get(from..from + 4).filter(|year| {
            (year.starts_with("19") || year.starts_with("20")) && year.bytes().all(|b| b.is_ascii_digit())
        })
    };
    (0..date.len()).find_map(digits).unwrap_or_default().to_owned()
}
