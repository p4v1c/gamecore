//! Everything between a request and a feature. The only place, with each feature's `routes.rs`, that knows
//! `axum`.

mod answers;
mod background;
#[cfg(feature = "fake")]
mod dev;
mod guard;
mod pages;
mod readiness;
mod routes;
pub mod static_files;
#[cfg(test)]
pub mod testing;
#[cfg(test)]
mod tests;
mod websocket;

use std::{io, net::SocketAddr};

use axum::serve::ListenerExt;
use tokio::net::TcpListener;

pub use answers::{JsonBody, Path, Query, not_ready};
pub use background::{Task, run_tasks};
pub use guard::is_allowed;
pub use routes::router;

use crate::App;

/// This PC only: the home network comes through Caddy, which asks for the password.
pub async fn listen(port: u16) -> io::Result<TcpListener> {
    TcpListener::bind(("127.0.0.1", port)).await
}

/// Answers until the server stops.
pub async fn serve(listener: TcpListener, app: App) -> io::Result<()> {
    let stopping = app.stopping.clone();
    let listener = listener.tap_io(|connection| {
        if let Err(error) = connection.set_nodelay(true) {
            log::debug!("a connection keeps its delay: {error}");
        }
    });
    axum::serve(listener, router(app).into_make_service_with_connect_info::<SocketAddr>())
        .with_graceful_shutdown(stopping.cancelled_owned())
        .await
}
