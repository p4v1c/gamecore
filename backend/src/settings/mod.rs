//! The settings of the PC itself. One module per page of the interface.

pub mod audio;
pub mod bluetooth;
pub mod display;
pub mod home_network;
pub mod portal;
pub mod usb;
pub mod wifi;

use axum::Router;

use crate::{App, foundation::paths::Paths, server::Task};

/// One field per module that keeps something.
pub struct State {
    pub bluetooth: bluetooth::State,
    pub display: display::State,
    pub portal: portal::State,
    pub usb: usb::State,
    pub wifi: wifi::State,
}

impl State {
    pub fn new(paths: &Paths) -> Self {
        Self {
            bluetooth: bluetooth::State::new(paths),
            display: display::State::new(paths),
            portal: portal::State::new(paths),
            usb: usb::State::new(paths),
            wifi: wifi::State::new(paths),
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

/// What runs beside the server for as long as it lives.
pub fn background() -> Vec<Task> {
    [
        bluetooth::background(),
        display::background(),
        portal::background(),
        usb::background(),
        wifi::background(),
    ]
    .into_iter()
    .flatten()
    .collect()
}
