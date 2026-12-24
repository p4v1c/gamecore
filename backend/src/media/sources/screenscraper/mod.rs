//! ScreenScraper: texts, pictures, clips and papers of a game, found by its file or by its name. Spec 03 §3.1.

mod answer;
mod client;
mod consoles;
mod hashes;
mod search;

pub use client::{Client, download, is_configured};
pub use consoles::{Consoles, consoles_for};
pub use hashes::of as hashes_of;
pub use search::search;

pub const NAME: &str = "screenscraper";

#[cfg(test)]
mod tests;
