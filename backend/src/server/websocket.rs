//! `/ws`: every event of GameCore, to whoever shows them. Spec 01 §2.10.

use std::{sync::Arc, time::Duration};

use axum::{
    Router,
    extract::{
        State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    response::Response,
    routing::any,
};
use tokio::{
    sync::broadcast::Receiver,
    time::{Instant, interval_at, timeout},
};

use crate::{App, bezels, discord, foundation::Event, launch};

/// A client that takes nothing for this long is closed. It comes back and is told where things are.
const SEND: Duration = Duration::from_secs(2);
/// As the present edition. A client that did not answer the last one is gone.
const PING: Duration = Duration::from_secs(20);
/// Clients have nothing to say here.
const LONGEST_MESSAGE: usize = 64 * 1024;

pub fn routes() -> Router<App> {
    Router::new().route("/ws", any(connect))
}

async fn connect(State(app): State<App>, upgrade: WebSocketUpgrade) -> Response {
    upgrade.max_message_size(LONGEST_MESSAGE).on_upgrade(async move |mut socket| {
        // Before the state is read, so that nothing sent in between is missed.
        let events = app.events.subscribe();
        follow(&app, &mut socket, events).await;
        let _ = timeout(SEND, socket.send(Message::Close(None))).await;
    })
}

/// Ends when the client does, or cannot follow.
async fn follow(app: &App, socket: &mut WebSocket, mut events: Receiver<Arc<str>>) -> Option<()> {
    // Always, and even when nothing runs: a client that missed the end of a game would keep the pad for it.
    let running = Event::GameRunning(launch::session(app));
    let first = [Some(running), Some(Event::DiscordState(discord::state(app))), bezels::shown(app)];
    for event in first.into_iter().flatten() {
        send(socket, Message::text(event.to_frame())).await?;
    }
    let mut pings = interval_at(Instant::now() + PING, PING);
    let mut is_answering = true;
    loop {
        tokio::select! {
            () = app.stopping.cancelled() => return None,
            // An error: the client fell too far behind.
            event = events.recv() => send(socket, Message::text(event.ok()?.as_ref())).await?,
            said = socket.recv() => {
                said?.ok()?;
                is_answering = true;
            }
            _ = pings.tick() => {
                if !std::mem::replace(&mut is_answering, false) {
                    return None;
                }
                send(socket, Message::Ping(Vec::new().into())).await?;
            }
        }
    }
}

async fn send(socket: &mut WebSocket, message: Message) -> Option<()> {
    timeout(SEND, socket.send(message)).await.ok()?.ok()
}
