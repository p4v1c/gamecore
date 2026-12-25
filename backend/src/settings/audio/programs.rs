//! The programs that play, one row each, whatever the number of their streams.

use std::{
    collections::BTreeMap,
    sync::{Mutex as BlockingMutex, PoisonError},
};

use platform::{AudioLevel, INTERFACE_SOUND, LevelChange, SoundStream};
use serde::Serialize;
use tokio::sync::Mutex;

use super::{LIMIT, clamp_percent, kept::Kept};
use crate::{
    App, discord,
    foundation::{Error, SystemId, errors::Result, paths::Paths},
    launch::{self, SessionKind, SessionRow, SessionState},
    library,
};

/// In front of the name of a program GameCore did not start: no id of a console has a `:`.
pub const OTHER: &str = "other:";

pub struct State {
    /// One change at a time.
    pub changes: Mutex<()>,
    /// What is asked of each program and not done yet. A frozen one takes half a second to obey, and a pad
    /// held down asks faster: what waits becomes one change.
    asked: BlockingMutex<BTreeMap<String, LevelChange>>,
    pub kept: Kept,
}

impl State {
    pub fn new(paths: &Paths) -> Self {
        Self { changes: Mutex::default(), asked: BlockingMutex::default(), kept: Kept::new(paths) }
    }

    fn ask(&self, id: &str, change: LevelChange) {
        let mut asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
        let all = asked.entry(id.to_owned()).or_default();
        all.percent = change.percent.or(all.percent);
        all.muted = change.muted.or(all.muted);
    }

    fn take(&self, id: &str) -> Option<LevelChange> {
        self.asked.lock().unwrap_or_else(PoisonError::into_inner).remove(id)
    }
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
    let state = &app.settings.audio;
    state.ask(&id, LevelChange { percent, muted });
    let _alone = state.changes.lock().await;
    // None: done with the change of another press.
    let Some(change) = state.take(&id) else { return Ok(()) };
    let is_done = app.workers.run("audio", LIMIT, move || {
        let audio = &of_worker.machine.audio;
        let streams = audio.streams()?;
        let mine = one_row(&of_worker, &streams, &id);
        let Some(present) = mine.iter().map(|stream| stream.level).reduce(both) else { return Ok(false) };
        if !audio.keeps_levels() && !id.starts_with(OTHER) {
            let muted = change.muted.unwrap_or(present.muted);
            let level = AudioLevel { percent: change.percent.unwrap_or(present.percent), muted };
            of_worker.settings.audio.kept.remember(&of_worker, &streams, &id, level);
        }
        // One that is ending must not keep the others from theirs.
        let set: Vec<_> = mine.iter().map(|stream| audio.set_stream(&stream.id, change)).collect();
        for done in set {
            done?;
        }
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

/// Those of one row of the page. None: there is no such row.
fn one_row<'a>(app: &App, streams: &'a [SoundStream], id: &str) -> Vec<&'a SoundStream> {
    if id == INTERFACE_SOUND {
        return Vec::new();
    }
    let is_shown = |stream: &&SoundStream| stream.is_playing || !id.starts_with(OTHER);
    streams.iter().filter(is_shown).filter(|stream| owner(app, stream) == id).collect()
}

/// Two streams of one program: heard as the louder one, and muted when both are.
fn both(one: AudioLevel, other: AudioLevel) -> AudioLevel {
    AudioLevel { percent: one.percent.max(other.percent), muted: one.muted && other.muted }
}

/// The id of who plays: of a console, of an application, of Discord, or its own name.
pub fn owner(app: &App, stream: &SoundStream) -> String {
    let by_process = |pid| match launch::owner_of(app, pid) {
        Some(system) => Some(system.to_string()),
        None => discord::is_its_process(app, pid).then(|| discord::SOUND_ID.to_owned()),
    };
    let id = stream.process.and_then(by_process).or_else(|| stream.sound_id.clone());
    id.unwrap_or_else(|| format!("{OTHER}{}", stream.name))
}

fn rows(app: &App, streams: &[SoundStream]) -> Vec<Program> {
    let mut ids: Vec<String> = streams.iter().map(|stream| owner(app, stream)).collect();
    ids.sort_unstable();
    ids.dedup();
    let row = |id: String| {
        let mine = one_row(app, streams, &id);
        let level = mine.iter().map(|stream| stream.level).reduce(both)?;
        Some(describe(app, id, &mine.first()?.name, level))
    };
    let mut rows: Vec<Program> = ids.into_iter().filter_map(row).collect();
    rows.sort_by_cached_key(|row| (row.kind, row.name.to_lowercase(), row.id.clone()));
    rows
}

fn describe(app: &App, id: String, own_name: &str, level: AudioLevel) -> Program {
    let system = SystemId::parse(&id);
    let session = system.as_ref().and_then(|system| session_of(app, system));
    let (name, kind) = match (&session, &system) {
        _ if id == discord::SOUND_ID => ("Discord".to_owned(), Kind::App),
        (_, None) => (own_name.to_owned(), Kind::Other),
        (Some(session), _) if session.kind == SessionKind::Game => (title(app, session), Kind::Game),
        (_, Some(system)) => {
            (library::find(app, system).map_or_else(|| id.clone(), |tile| tile.label), Kind::App)
        }
    };
    let paused = session.is_some_and(|session| session.state == SessionState::Background);
    Program { id, name, kind, volume: level.percent, muted: level.muted, paused }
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
