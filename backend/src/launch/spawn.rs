//! The start itself: the environment, the intent on the disk, the process. Spec 05 §1.4.

use std::{ffi::OsString, sync::Arc, time::Duration};

use platform::{EnvChange, Launch, SESSION_VARIABLE, SavedTree, SpawnError, Tree};

use super::{
    session_file::{self, Row},
    sessions::{Claim, Session, now},
};
use crate::{
    App, controllers,
    foundation::{Error, config, crash_point, errors::Result, log_files, worker::Deadline},
    packs::LaunchPlan,
    profiles::{self, Placement},
};

/// An old disk may have to spin up for the program.
const LIMIT: Duration = Duration::from_secs(30);
const PAD_NAMES: &str = "SDL_GAMECONTROLLERCONFIG_FILE";

/// The file names the session before there is a process, so that no cut leaves a game nobody knows of.
pub async fn start(app: &App, claim: &Claim, plan: LaunchPlan, placement: Placement) -> Result<Arc<Session>> {
    let name = session_name()?;
    let started_at = now();
    let of_worker = app.clone();
    let player = app.workers.run("playtime", LIMIT, move || profiles::active(&of_worker)).await;
    let player = player.ok().map(|profile| profile.id.to_string());
    let named = SavedTree { job: Some(name.clone()), ..SavedTree::default() };
    claim.write_intent(Row::new(&plan, claim.run, named, started_at, player.clone()));
    session_file::write(app).await.map_err(|_| {
        let label = &plan.label;
        Error::unavailable(format!(
            "{label} could not start: GameCore cannot write on its disk. It may be full."
        ))
    })?;
    crash_point("launch:intent");

    let tree = spawn(app, &plan, placement, name).await?;
    crash_point("launch:spawned");
    let session = claim.open(plan, tree, started_at, player);
    session_file::save(app).await;
    crash_point("launch:saved");
    log::info!("{} runs, session {}", session.plan.game.game_key, session.run.0);
    Ok(session)
}

fn session_name() -> Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes)?;
    let letters: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(format!(r"Local\GameCore-{letters}"))
}

async fn spawn(app: &App, plan: &LaunchPlan, placement: Placement, name: String) -> Result<Arc<dyn Tree>> {
    let (of_worker, of_plan) = (app.clone(), plan.clone());
    let deadline = Deadline::after(LIMIT);
    let started = app.workers.run("processes", LIMIT + Duration::from_secs(1), move || {
        let launch = command(&of_worker, &of_plan, placement, name);
        let tree = match of_worker.machine.processes.spawn(launch) {
            Ok(tree) => Arc::<dyn Tree>::from(tree),
            Err(error) => return Ok(Err(error)),
        };
        // Nobody waits any more: it must not stay on the screen, known to nobody.
        if deadline.commit(|| ()).is_none() {
            tree.terminate()?;
        }
        Ok::<_, Error>(Ok(tree))
    });
    started.await?.map_err(|error| {
        app.machine.desktop_access.forget();
        Error::unavailable(refusal(plan, error))
    })
}

fn refusal(plan: &LaunchPlan, error: SpawnError) -> String {
    let reason = match error {
        SpawnError::NotFound => {
            "its program is missing. Install it again in Settings > Emulators & apps.".to_owned()
        }
        SpawnError::NotExecutable => "its program may not be run.".to_owned(),
        SpawnError::NeedsElevation => "it asks for administrator rights.".to_owned(),
        SpawnError::NoShell => "part of GameCore has stopped. Restart the PC from the Power menu.".to_owned(),
        SpawnError::ScriptChanged => format!("{} changed as it started.", plan.game.game_key),
        SpawnError::Other(cause) => cause,
    };
    format!("{} could not start: {reason}", plan.label)
}

/// Blocks.
fn command(app: &App, plan: &LaunchPlan, placement: Placement, name: String) -> Launch {
    let logs = app.paths.logs();
    let system = plan.game.system_id.as_str();
    let words = [plan.program.as_os_str()].into_iter().chain(plan.args.iter().map(OsString::as_os_str));
    let line = words.map(|word| word.to_string_lossy()).collect::<Vec<_>>().join(" ");
    let pack_logs = log_files::pack_folder(&logs, system);
    if let Err(error) = std::fs::create_dir_all(&pack_logs) {
        log::warn!("{}: {error}", pack_logs.display());
    }

    // The later ones win.
    let EnvChange { mut set, mut remove } = app.machine.desktop_access.child_env();
    set.push((SESSION_VARIABLE.into(), name.into()));
    set.push(("GAMECORE_LOG_DIR".into(), pack_logs.into()));
    // The pads look the same to the reader, to the probes and to the game.
    let hints = app.machine.pad_facts.sdl_hints().iter().filter(|(name, _)| std::env::var_os(name).is_none());
    set.extend(hints.map(|(name, value)| (name.into(), value.into())));
    if let (None, Some(names)) = (std::env::var_os(PAD_NAMES), controllers::mapping_file(app)) {
        set.push((PAD_NAMES.into(), names.into()));
    }
    set.extend(placement.env.into_iter().map(|(name, value)| (name.into(), value.into())));
    set.extend(plan.env.set.iter().cloned());
    remove.extend(plan.env.remove.iter().cloned());
    remove.extend(config::SECRETS.map(OsString::from));
    Launch {
        program: plan.program.clone(),
        args: plan.args.clone(),
        env: EnvChange { set, remove },
        folder: plan.folder.clone(),
        log: log_files::open_launch(&logs, system, &plan.game.game_key, &line),
        as_user: plan.as_user,
        held_script: plan.port.as_ref().and_then(|port| port.sha256),
        sound_id: Some(system.to_owned()),
        is_call: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{foundation::config, launch::tests::plan, packs::PlanKind, server::testing::TestServer};

    // An emulator may send its environment away with the report of a crash.
    #[test]
    fn a_program_is_not_given_the_keys_of_the_picture_services() {
        let server = TestServer::start();
        let placement = Placement { run: crate::foundation::RunId(1), env: Vec::new() };
        let plan = plan("nes", "a.nes", PlanKind::Game, None);
        let removed = command(&server.app, &plan, placement, "x".into()).env.remove;
        for name in config::SECRETS {
            assert!(removed.iter().any(|removed| removed == name), "{name}");
        }
    }
}
