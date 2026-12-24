//! A launch, from the press to a running game. Spec 05 §1.1, §1.2.
//!
//! Everything is refused before anything is touched, then prepared, then started. A launch that fails after
//! its saves were placed gives them back before it says so.

use std::{
    fs::File,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use axum::http::StatusCode;

use super::{
    SessionKind, cover, ending, preparation, session_file,
    sessions::{Claim, Sessions},
    spawn, switching, window,
};
use crate::{
    App, bezels, discord,
    foundation::{Error, Event, GameKey, RunId, SystemId, errors::Result},
    packs::{self, LaunchPlan, PlanKind, Tile},
    ports, power,
};

const LIMIT: Duration = Duration::from_secs(10);
/// Its window is one of ours.
const DISCORD: Duration = Duration::from_secs(3);

pub struct Launched {
    pub game: GameKey,
    pub is_resumed: bool,
}

/// The game or the application of a tile.
pub async fn launch(app: &App, system: Option<&SystemId>, rom: &str, game_key: &str) -> Result<Launched> {
    let tile = find(app, system).await?.ok_or_else(|| Error::not_found("System not found"))?;
    let rom = Some(rom).filter(|rom| !rom.is_empty()).map(PathBuf::from);
    let name = match (&rom, game_key) {
        (Some(rom), "") => rom.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        (None, "") => tile.id.to_string(),
        (_, key) => key.to_owned(),
    };
    let game = GameKey { game_key: name, system_id: tile.id.clone() };
    let claim = claim(app, &game).await?;
    if let Some(rom) = &rom {
        let (of_worker, tile, rom) = (app.clone(), tile.clone(), rom.clone());
        app.workers.run("files", LIMIT, move || check_rom(&of_worker, &tile, &rom)).await?;
    }
    if resume_or_refuse(app, &game, tile.is_app()).await?.is_some() {
        return Ok(Launched { game, is_resumed: true });
    }
    let plan = plan_of(app.clone(), tile, game.clone(), rom);
    run(app, claim, game.clone(), plan).await?;
    Ok(Launched { game, is_resumed: false })
}

/// A program whose plan is known.
pub async fn start(app: &App, plan: LaunchPlan) -> Result<RunId> {
    let game = plan.game.clone();
    let claim = claim(app, &game).await?;
    if let Some(run) = resume_or_refuse(app, &game, plan.kind == PlanKind::App).await? {
        return Ok(run);
    }
    run(app, claim, game, async { Ok((plan, None)) }).await
}

async fn find(app: &App, system: Option<&SystemId>) -> Result<Option<Tile>> {
    let Some(system) = system.cloned() else { return Ok(None) };
    let of_worker = app.clone();
    app.workers
        .run("library", LIMIT, move || {
            let tiles = packs::tiles(&of_worker)?;
            let is_it = |tile: &&Tile| tile.id.as_str().eq_ignore_ascii_case(system.as_str());
            Ok::<_, Error>(tiles.iter().find(is_it).cloned())
        })
        .await
}

async fn claim(app: &App, game: &GameKey) -> Result<Claim> {
    let claim = {
        // Not in the middle of a suspend, which leaves the screen free for an instant.
        let _alone = app.launch.sessions.moves.lock().await;
        ending::finish_the_dead(app).await;
        Sessions::claim(app, game)?
    };
    // Opened since the press that asked for this game. One pad, one screen.
    let _ = tokio::time::timeout(DISCORD, discord::hide(app)).await;
    Ok(claim)
}

/// The file must be inside the folder of its console, or anybody on the network could start any program.
/// Blocks.
fn check_rom(app: &App, tile: &Tile, rom: &Path) -> Result<()> {
    let folder = tile.roms_path.as_deref().and_then(|path| app.paths.resolve_data_path(path));
    let folder = folder.ok_or_else(|| Error::bad_request("System has no ROMs path configured"))?;
    // Windows sends the player's password to the PC a path names, as soon as it is looked at.
    let is_elsewhere = is_on_network(rom) && !is_on_network(&folder);
    let inside = || Some(real_path(rom)?.starts_with(real_path(&folder)?));
    if is_elsewhere || inside() != Some(true) {
        return Err(Error::refused(StatusCode::FORBIDDEN, "ROM path is outside the system's ROMs directory"));
    }
    Ok(())
}

fn is_on_network(path: &Path) -> bool {
    let path = path.to_string_lossy();
    path.replace('\\', "/").starts_with("//")
}

/// With every link followed, as far as the path exists: a pulled disk has its own sentence.
fn real_path(path: &Path) -> Option<PathBuf> {
    match path.canonicalize() {
        Ok(real) => Some(real),
        // `..` has no name, so it ends here.
        Err(_) => Some(real_path(path.parent()?)?.join(path.file_name()?)),
    }
}

/// Choosing what is suspended brings it back. Another game would share its emulator and its pads.
async fn resume_or_refuse(app: &App, game: &GameKey, is_app: bool) -> Result<Option<RunId>> {
    let view = app.launch.sessions.view();
    if let Some(same) = view.background.iter().find(|row| row.game == *game) {
        switching::resume_claimed(app, same.session).await?;
        return Ok(Some(same.session));
    }
    match view.background.iter().find(|row| row.kind == SessionKind::Game) {
        Some(held) if !is_app => Err(Error::conflict(format!(
            "Another game is still running ({}). Close it before starting a different game",
            held.game.game_key
        ))),
        _ => Ok(None),
    }
}

/// The plan, and the file it was judged by when the emulator reads that file by itself: nobody may change it
/// before the game is over.
async fn plan_of(
    app: App,
    tile: Tile,
    game: GameKey,
    rom: Option<PathBuf>,
) -> Result<(LaunchPlan, Option<File>)> {
    let of_worker = app.clone();
    let made = app.workers.run("packs", LIMIT, move || {
        let port = rom.as_deref().map(|rom| ports::plan(&of_worker, &tile, rom)).transpose()?.flatten();
        let (plan, held) = match (port, rom.as_deref()) {
            (Some(port), _) => (port, None),
            (None, None) => (packs::launch_plan(&of_worker, &tile, None)?, None),
            (None, Some(rom)) => {
                let plan = packs::launch_plan(&of_worker, &tile, Some(rom))?;
                (plan, ports::hold(&of_worker, &tile, rom)?)
            }
        };
        // The game a page knows by its own key keeps it.
        Ok::<_, Error>((LaunchPlan { game, ..plan }, held))
    });
    made.await
}

/// Prepares and starts the plan. Whatever goes wrong, a panic too, ends here: the saves are given back, the
/// place is free again, and the TV is told.
async fn run(
    app: &App,
    claim: Claim,
    game: GameKey,
    plan: impl Future<Output = Result<(LaunchPlan, Option<File>)>> + Send + 'static,
) -> Result<RunId> {
    let run = claim.run;
    let claim = Arc::new(claim);
    let (of_task, claim_of_task) = (app.clone(), claim.clone());
    let work = tokio::spawn(async move {
        let (plan, held) = plan.await?;
        prepare_and_start(&of_task, &claim_of_task, plan, held).await
    });
    let Err(error) = work.await.unwrap_or_else(|fault| Err(fault.into())) else { return Ok(run) };
    if app.launch.sessions.get(run).is_some() {
        // It runs: its saves are in use, and it ends like any other.
        log::error!("{}: a fault after its start: {}", game.game_key, error.words());
        return Ok(run);
    }
    log::warn!("{} was not started: {}", game.game_key, error.words());
    ending::release_saves(app, run).await;
    drop(claim);
    session_file::save(app).await;
    let detail = match &error {
        Error::Refused { detail, .. } => detail.clone(),
        Error::Failed(_) => format!("{} could not start. GameCore's log says why.", game.game_key),
    };
    app.events.send(&Event::GameFailed { game, detail });
    Err(error)
}

async fn prepare_and_start(app: &App, claim: &Claim, plan: LaunchPlan, held: Option<File>) -> Result<()> {
    preparation::check(app, &plan).await?;
    // Asked from the home network, the TV may be dark: it would swallow the button that leaves the game.
    let _ = tokio::time::timeout(LIMIT, power::wake(app)).await;
    let (of_worker, processes) = (app.clone(), app.machine.processes.clone());
    let most = app.workers.run("games", LIMIT, move || {
        Ok::<_, Error>(of_worker.launch.sessions.most(|| processes.installed_memory()))
    });
    app.launch.sessions.check_room(most.await?)?;

    let (plan, placement) = preparation::prepare(app, claim, plan).await?;
    let cover = cover::announce(app, &plan).await;
    let session = match spawn::start(app, claim, plan, placement).await {
        Ok(session) => session,
        Err(error) => {
            if let Some(cover) = &cover {
                cover.drop_now(app);
            }
            return Err(error);
        }
    };
    if let Some(held) = held {
        let session = session.clone();
        tokio::spawn(async move {
            session.over.cancelled().await;
            drop(held);
        });
    }
    app.events.send(&Event::GameStarted { game: session.plan.game.clone(), session: session.run });
    power::on_session(app, true);
    let shown = window::present(app, &session);
    if let Some(cover) = cover {
        tokio::spawn(cover::follow(app.clone(), cover, session.clone(), shown));
    }
    window::announce_devices(app, &session);
    let (app, run) = (app.clone(), session.run);
    tokio::spawn(async move { bezels::attach(&app, run).await });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_followed_as_far_as_it_exists() {
        let folder = tempfile::tempdir().unwrap();
        let here = folder.path().canonicalize().unwrap();
        assert_eq!(real_path(&folder.path().join("disk/a.nes")), Some(here.join("disk/a.nes")));
        assert_eq!(real_path(&folder.path().join("disk/../../a.nes")), None);
        assert!(is_on_network(Path::new(r"\\pc\share\a.nes")) && is_on_network(Path::new("//pc/a")));
        assert!(!is_on_network(Path::new("/pc/a")));
    }
}
