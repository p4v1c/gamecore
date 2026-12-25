//! The sound page: the volume, the output the TV or the speakers are on, and the level of each program that
//! plays. Spec 08 §1.9, §2.4.
//!
//! The example of `CONTRIBUTING.md`: every feature is made like this one.

mod kept;
mod programs;
mod routes;
#[cfg(test)]
mod tests;

use std::time::Duration;

use platform::{AudioLevel, AudioOutput};

use crate::{
    App,
    foundation::{Event, errors::Result},
};

pub use kept::bring_back;
#[cfg(test)]
pub use kept::settle;
pub use programs::State;
pub use routes::routes;

/// More than the system's own limit, which gives a better reason.
const LIMIT: Duration = Duration::from_secs(8);
/// Shown when the system does not say: the slider then starts at the top, as it always did.
const UNKNOWN: AudioLevel = AudioLevel { percent: 100, muted: false };

pub async fn level(app: &App) -> AudioLevel {
    let audio = app.machine.audio.clone();
    app.workers.run("audio", LIMIT, move || audio.level()).await.unwrap_or_else(|error| {
        log::warn!("the volume cannot be read: {}", error.words());
        UNKNOWN
    })
}

/// Empty when the system does not say: the page then shows no choice.
pub async fn outputs(app: &App) -> Vec<AudioOutput> {
    let audio = app.machine.audio.clone();
    app.workers.run("audio", LIMIT, move || audio.outputs()).await.unwrap_or_else(|error| {
        log::warn!("the outputs cannot be read: {}", error.words());
        Vec::new()
    })
}

/// Gives the volume that was set: `wanted` brought between 0 and 100.
pub async fn set_volume(app: &App, wanted: i64) -> Result<u8> {
    let percent = clamp_percent(wanted);
    let audio = app.machine.audio.clone();
    app.workers.run("audio", LIMIT, move || audio.set_volume(percent)).await?;
    announce(app).await;
    Ok(percent)
}

pub async fn choose_output(app: &App, id: String) -> Result<()> {
    let audio = app.machine.audio.clone();
    let wanted = id.clone();
    app.workers.run("audio", LIMIT, move || audio.choose_output(&wanted)).await?;
    log::info!("the sound goes to {id:?}");
    // Each output has its own volume.
    announce(app).await;
    Ok(())
}

async fn announce(app: &App) {
    let AudioLevel { percent, muted } = level(app).await;
    app.events.send(&Event::AudioChanged { volume: percent, muted });
}

fn clamp_percent(wanted: i64) -> u8 {
    u8::try_from(wanted.clamp(0, 100)).unwrap_or(100)
}
