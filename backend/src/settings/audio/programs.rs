//! The programs that play, one row each, whatever the number of their streams.
//!
//! The system remembers the levels; GameCore keeps none.

use platform::{INTERFACE_SOUND, LevelChange, SoundStream};
use serde::Serialize;
use tokio::sync::Mutex;

use super::{LIMIT, clamp_percent};
use crate::{
    App, discord,
    foundation::{Error, SystemId, errors::Result},
    launch::{self, SessionKind, SessionRow, SessionState},
    library,
};

/// In front of the name of a program GameCore did not start: no id of a console has a `:`.
const OTHER: &str = "other:";

#[derive(Default)]
pub struct State {
    /// Two presses in a row land in their order.
    changes: Mutex<()>,
}

/// In the order of the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Game,
    App,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Program {
    pub id: String,
    /// Of a game: as the library shows it, which the interface still arranges.
    pub name: String,
    pub kind: Kind,
    pub volume: u8,
    pub muted: bool,
    /// Suspended behind the interface or Discord.
    pub paused: bool,
}

/// # Errors
/// 503: the system does not say. An empty list means that nothing plays.
pub async fn list(app: &App) -> Result<Vec<Program>> {
    let of_worker = app.clone();
    let listed = app.workers.run("audio", LIMIT, move || {
        let streams = of_worker.machine.audio.streams()?;
        Ok::<_, Error>(rows(&of_worker, &streams))
    });
    listed.await.map_err(|error| {
        log::warn!("the programs that play cannot be read: {}", error.words());
        Error::unavailable("Could not read which applications are playing")
    })
}

/// Sets every stream of one program. A volume above zero ends a mute, as the main one does.
///
/// # Errors
/// 404: it plays no more. 503: the system refused.
pub async fn set(app: &App, id: String, volume: Option<i64>, muted: Option<bool>) -> Result<()> {
    let percent = volume.map(clamp_percent);
    let muted = muted.or(percent.filter(|percent| *percent > 0).map(|_| false));
    let of_worker = app.clone();
    let _in_order = app.settings.audio.changes.lock().await;
    let is_done = app.workers.run("audio", LIMIT, move || {
        let audio = &of_worker.machine.audio;
        let streams = audio.streams()?;
        let mut mine = streams.iter().filter(|stream| owner(&of_worker, stream) == id).peekable();
        if id == INTERFACE_SOUND || mine.peek().is_none() {
            return Ok(false);
        }
        mine.try_for_each(|stream| audio.set_stream(&stream.id, LevelChange { percent, muted }))?;
        Ok::<_, Error>(true)
    });
    match is_done.await {
        Ok(true) => Ok(()),
        Ok(false) => Err(Error::not_found("This application is not playing any more")),
        Err(error) => {
            log::warn!("the level of a program was not changed: {}", error.words());
            Err(Error::unavailable("The sound system refused the change"))
        }
    }
}

/// The id of who plays: of a console, of an application, of Discord, or its own name.
fn owner(app: &App, stream: &SoundStream) -> String {
    let by_process = |pid| match launch::owner_of(app, pid) {
        Some(system) => Some(system.to_string()),
        None => discord::is_its_process(app, pid).then(|| discord::SOUND_ID.to_owned()),
    };
    let id = stream.process.and_then(by_process).or_else(|| stream.sound_id.clone());
    id.unwrap_or_else(|| format!("{OTHER}{}", stream.name))
}

fn rows(app: &App, streams: &[SoundStream]) -> Vec<Program> {
    let mut rows: Vec<Program> = Vec::new();
    for stream in streams {
        let id = owner(app, stream);
        if id == INTERFACE_SOUND {
            continue;
        }
        let level = stream.level;
        match rows.iter_mut().find(|row| row.id == id) {
            Some(row) => {
                row.volume = row.volume.max(level.percent);
                row.muted &= level.muted;
            }
            None => rows.push(describe(app, id, stream)),
        }
    }
    rows.sort_by_cached_key(|row| (row.kind, row.name.to_lowercase(), row.id.clone()));
    rows
}

fn describe(app: &App, id: String, stream: &SoundStream) -> Program {
    let system = SystemId::parse(&id);
    let session = system.as_ref().and_then(|system| session_of(app, system));
    let (name, kind) = match (&session, &system) {
        _ if id == discord::SOUND_ID => ("Discord".to_owned(), Kind::App),
        (_, None) => (stream.name.clone(), Kind::Other),
        (Some(session), _) if session.kind == SessionKind::Game => (title(app, session), Kind::Game),
        (_, Some(system)) => {
            (library::find(app, system).map_or_else(|| id.clone(), |tile| tile.label), Kind::App)
        }
    };
    let paused = session.is_some_and(|session| session.state == SessionState::Background);
    Program { id, name, kind, volume: stream.level.percent, muted: stream.level.muted, paused }
}

fn session_of(app: &App, system: &SystemId) -> Option<SessionRow> {
    let sessions = launch::session(app);
    sessions.front.into_iter().chain(sessions.background).find(|session| session.game.system_id == *system)
}

fn title(app: &App, session: &SessionRow) -> String {
    let key = &session.game.game_key;
    let games = library::list(app, &session.game.system_id).unwrap_or_default();
    games.into_iter().find(|game| game.filename == *key).map_or_else(|| key.clone(), |game| game.display_name)
}
