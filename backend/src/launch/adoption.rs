//! Finds the games a former server left. Spec 05 §1.11.
//!
//! They are not our children, and are followed, frozen and ended like the others all the same.

use std::{ffi::OsString, sync::Arc, time::Duration};

use platform::Tree;

use super::{SessionState, session_file};
use crate::{
    App,
    foundation::{Error, PackId},
    packs::{self, PlanKind},
    power,
};

const LIMIT: Duration = Duration::from_secs(20);

pub async fn adopt(app: &App) {
    let of_worker = app.clone();
    let done = app.workers.run("processes", LIMIT, move || {
        find_all(&of_worker);
        Ok::<_, Error>(())
    });
    if let Err(error) = done.await {
        log::error!("the games left running were not all found: {}", error.words());
        return;
    }
    // Also when nothing was found, which takes the old file away.
    session_file::save(app).await;
    power::on_session(app, app.launch.sessions.front().is_some());
}

/// Blocks.
fn find_all(app: &App) {
    let sessions = &app.launch.sessions;
    for mut found in sessions.file.read() {
        let name = found.plan.game.game_key.clone();
        let command: Vec<OsString> =
            [found.plan.program.clone().into()].into_iter().chain(found.plan.args.iter().cloned()).collect();
        let Some(tree) = app.machine.processes.reopen(&found.tree, &command) else {
            log::info!("{name} had ended");
            continue;
        };
        if found.plan.kind != PlanKind::Port {
            found.plan.pack =
                PackId::parse(found.plan.game.system_id.as_str()).and_then(|id| packs::pack(app, &id));
            if let Some(pack) = &found.plan.pack {
                found.plan.label.clone_from(pack.emulator_name.as_ref().unwrap_or(&pack.label));
            }
        }
        let tree: Arc<dyn Tree> = tree.into();
        // Two in front: the cut came in the middle of a swap.
        let wants_front = found.state == SessionState::Foreground && sessions.front().is_none();
        let state = settle(&*tree, wants_front);
        if state == SessionState::Background && found.suspended_at == 0.0 {
            found.suspended_at = super::sessions::now();
        }
        let session = sessions.adopt(found, tree, state);
        log::info!("{name} was still running: session {}, {state:?}", session.run.0);
    }
}

/// Makes the processes what the file says they are. Thawed first in both cases: the cut may have come in the
/// middle of a suspend. A game that will not freeze is told as running, never as frozen.
fn settle(tree: &dyn Tree, wants_front: bool) -> SessionState {
    if let Err(error) = tree.resume() {
        log::warn!("a game found again stays frozen: {error}");
        return SessionState::Background;
    }
    if wants_front {
        return SessionState::Foreground;
    }
    match tree.suspend() {
        Ok(()) => SessionState::Background,
        Err(error) => {
            log::warn!("a game found again will not freeze: {error}");
            SessionState::Foreground
        }
    }
}
