//! A save the game made that its emulator has not written to the disk yet. Its log tells both moments.
//! Spec 04 §1.6, E5.

use std::time::Duration;

use platform::files;
use regex::Regex;
use tokio::time::Instant;

use super::pack_paths::expand;
use crate::{
    App,
    packs::{LateSave, LaunchPlan, Pack},
};

const POLL: Duration = Duration::from_millis(500);
const READ: Duration = Duration::from_secs(3);

/// Waits until the emulator has written its last save. `false`: `limit` passed, and one is still held. A
/// limit of zero asks without waiting.
pub async fn wait_late_saves(app: &App, plan: &LaunchPlan, limit: Duration) -> bool {
    let end = Instant::now() + limit;
    let mut has_waited = false;
    while is_held(app, plan).await {
        if Instant::now() + POLL > end {
            return false;
        }
        tokio::time::sleep(POLL).await;
        has_waited = true;
    }
    if has_waited {
        // The line of the log comes just before the file.
        tokio::time::sleep(POLL).await;
    }
    true
}

async fn is_held(app: &App, plan: &LaunchPlan) -> bool {
    // A port is no emulator: nothing says when it saves.
    let Some(pack) = plan.pack.clone().filter(|_| plan.port.is_none()) else { return false };
    let Some(late) = pack.launch.as_ref().and_then(|launch| launch.late_save.clone()) else { return false };
    let of_worker = app.clone();
    let read = app.workers.run("late-saves", READ, move || holds_a_save(&of_worker, &pack, &late)).await;
    read.unwrap_or_else(|error| {
        log::warn!("a late save is not waited for: {}", error.words());
        false
    })
}

fn holds_a_save(app: &App, pack: &Pack, late: &LateSave) -> crate::foundation::errors::Result<bool> {
    let log = files::read_shared(&expand(app, pack, &late.log)?)?;
    let log = String::from_utf8_lossy(&log);
    let last = |pattern: &str| {
        Ok::<_, regex::Error>(Regex::new(pattern)?.find_iter(&log).last().map(|found| found.start()))
    };
    Ok(last(&late.held)? > last(&late.written)?)
}

#[cfg(test)]
mod tests {
    use std::{fs, sync::Arc};

    use platform::Os;
    use serde_json::json;

    use super::*;
    use crate::{profiles::testing::plan, server::testing::TestServer};

    fn plan_with(held: &str) -> LaunchPlan {
        let pack = json!({"id": "ps1", "kind": "emulator", "label": "PS1", "platform": "PS1", "color": "#00439c",
            "launch": {"path": "@HOME@/emu", "lateSave":
                {"log": "@HOME@/emu.log", "held": held, "written": "Saving card"}}});
        let pack = Pack::read(pack, Os::Linux).unwrap().unwrap();
        plan("ps1", "Comet.cue", Some(Arc::new(pack)))
    }

    // spec 04 R45
    #[tokio::test]
    async fn a_game_that_holds_a_save_is_waited_for() {
        let server = TestServer::start();
        let log = server.app.paths.roots().home.join("emu.log");
        let (app, plan) = (&server.app, plan_with("Writing sector"));
        let limit = Duration::from_millis(1200);

        assert!(wait_late_saves(app, &plan, limit).await, "no log at all");
        fs::write(&log, "Writing sector 3\nSaving card\n").unwrap();
        let start = Instant::now();
        assert!(wait_late_saves(app, &plan, limit).await);
        assert!(start.elapsed() < POLL, "nothing to save: it ends at once");

        fs::write(&log, "Saving card\nWriting sector 3\n").unwrap();
        assert!(!wait_late_saves(app, &plan, Duration::ZERO).await);
        assert!(!wait_late_saves(app, &plan, limit).await, "a save that never lands");
        assert!(start.elapsed() <= limit + POLL);

        let writer = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            fs::write(&log, "Writing sector 3\nSaving card\n").unwrap();
        });
        assert!(wait_late_saves(app, &plan, limit).await);
        writer.await.unwrap();
    }

    // spec 04 R45
    #[tokio::test]
    async fn a_pattern_that_cannot_be_read_holds_nothing_back() {
        let server = TestServer::start();
        fs::write(server.app.paths.roots().home.join("emu.log"), "Writing sector 3").unwrap();
        assert!(wait_late_saves(&server.app, &plan_with("(?!x"), Duration::ZERO).await);
        let mut port = plan_with("Writing");
        port.port = Some(crate::packs::PortScript { path: "/p.sh".into(), sha256: None, saves: vec![] });
        assert!(wait_late_saves(&server.app, &port, Duration::ZERO).await);
    }
}
