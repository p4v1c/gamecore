//! The settings of the PC itself. One module per page of the interface.

pub mod audio;
pub mod bluetooth;
pub mod display;
pub mod home_network;
pub mod portal;
pub mod wifi;

use axum::Router;

use crate::{App, foundation::paths::Paths};

/// One field per module that keeps something.
pub struct State {
    pub audio: audio::State,
    pub display: display::State,
    pub portal: portal::State,
}

impl State {
    pub fn new(paths: &Paths) -> Self {
        Self {
            audio: audio::State::default(),
            display: display::State::new(paths),
            portal: portal::State::new(paths),
        }
    }
}

pub fn routes() -> Router<App> {
    Router::new()
        .merge(audio::routes())
        .merge(bluetooth::routes())
        .merge(display::routes())
        .merge(portal::routes())
        .merge(wifi::routes())
}
