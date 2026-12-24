//! Pointing an emulator at the saves of who plays before it starts, and back when nobody plays any more.
//! Spec 04 §1.5.
//!
//! The first profile keeps the emulator's own places. A ledger, `.placed.json`, names every option and folder
//! before the first one is touched, with the games that need them: after a power cut the next start gives
//! everything back, also when the pack or the permission of a port is gone meanwhile.

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

use axum::http::StatusCode;
use platform::{crash_point, files};
use serde::{Deserialize, Serialize};
use tokio::sync::OwnedMutexGuard;

use super::{
    Profile,
    declared_saves::{Declared, declared},
    people, save_folders,
    save_options::{self, SaveOption, known},
};
use crate::{
    App,
    foundation::{Error, GameKey, RunId, errors::Result, text},
    launch::{self, SessionRow},
    packs::{self, LaunchPlan, PlanKind},
};

/// Windows tries a file another program holds for two seconds, and one game may need several.
const LIMIT: Duration = Duration::from_secs(15);
const NOT_PLACED: &str = "Could not set up this profile's saves, so the game did not start.";
const STILL_MOVING: &str = "The saves are still being set up. Try again.";

/// By the key of the saves: the pack that owns the emulator, or the ports of a console.
pub type Ledger = BTreeMap<String, Placed>;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Placed {
    /// The games that write there. Nobody: it could not be given back, and is tried again.
    games: Vec<PlacedGame>,
    options: Vec<SaveOption>,
    folders: Vec<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct PlacedGame {
    /// Of this server. The next one finds the game again by its name.
    run: RunId,
    #[serde(flatten)]
    game: GameKey,
}

/// Saves placed for one run. The ledger on disk is what counts; this is only its news.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    pub run: RunId,
    /// Added to the game's environment.
    pub env: Vec<(String, String)>,
}

/// One move of saves at a time, a switch of profile among them.
pub async fn lock(app: &App) -> Result<OwnedMutexGuard<()>> {
    tokio::time::timeout(LIMIT, app.profiles.moves.clone().lock_owned())
        .await
        .map_err(|_| Error::unavailable(STILL_MOVING))
}

/// Points the emulator, or the port, at the saves of the active profile. An error refuses the launch, in
/// words for the player; its cause is in the log and nothing stays placed.
pub async fn place_saves(app: &App, run: RunId, plan: &LaunchPlan) -> Result<Placement> {
    let placed = async {
        let held = lock(app).await?;
        let (of_worker, plan) = (app.clone(), plan.clone());
        // The worker keeps the lock: one that comes late is over before the next move.
        let work = move || {
            let _held = held;
            place(&of_worker, run, &plan, &people::active(&of_worker)?)
        };
        app.workers.run("saves", LIMIT, work).await
    };
    match placed.await {
        Ok(env) => Ok(Placement { run, env }),
        Err(error) => {
            log::error!("the saves of {} are not placed: {}", plan.game.system_id, error.words());
            // A worker that passed its limit may still place them: this waits for it, then undoes it.
            tokio::spawn(release_when_free(app.clone(), run));
            Err(Error::refused(StatusCode::INTERNAL_SERVER_ERROR, NOT_PLACED))
        }
    }
}

/// Gives the emulator its own places back, unless another game still writes there. Nothing when this run
/// placed nothing.
pub async fn release_saves(app: &App, run: RunId) -> Result<()> {
    // The end of a game does not wait for ever, but its saves are given back however late.
    let released = tokio::spawn(release_when_free(app.clone(), run));
    tokio::time::timeout(2 * LIMIT, released).await.map_err(|_| Error::unavailable(STILL_MOVING))??
}

async fn release_when_free(app: App, run: RunId) -> Result<()> {
    let held = app.profiles.moves.clone().lock_owned().await;
    let of_worker = app.clone();
    let work = move || {
        let _held = held;
        release(&of_worker, run)
    };
    let released = app.workers.run("saves", LIMIT, work).await;
    if let Err(error) = &released {
        log::error!("the saves are not given back, which is tried again later: {}", error.words());
    }
    released
}

/// Gives back the saves a power cut left placed, but those of an adopted game. Before the port opens.
pub async fn release_leftovers(app: &App) -> Result<()> {
    let held = lock(app).await?;
    let of_worker = app.clone();
    let session = launch::session(app);
    let running: Vec<_> = session.front.into_iter().chain(session.background).collect();
    let work = move || {
        let _held = held;
        remove_unfinished(&of_worker);
        keep_only(&of_worker, |games| found_again(games, &running))
    };
    app.workers.run("saves", LIMIT, work).await
}

/// Files a power cut left half written. They only take room: a refusal stops nothing.
fn remove_unfinished(app: &App) {
    for folder in [app.paths.profile_saves(), app.paths.profiles()] {
        match files::remove_leftovers(&folder) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                log::warn!("{} is not swept: {error}", folder.display());
            }
            _ => {}
        }
    }
}

/// The games of a former server that still run, by the number this one gave them.
fn found_again(placed: &[PlacedGame], running: &[SessionRow]) -> Vec<PlacedGame> {
    let again = |placed: &PlacedGame| {
        let row = running.iter().find(|row| row.game == placed.game)?;
        Some(PlacedGame { run: row.session, game: placed.game.clone() })
    };
    placed.iter().filter_map(again).collect()
}

fn root(app: &App) -> Result<PathBuf> {
    // Links lead there: compared as whole paths.
    Ok(std::path::absolute(app.paths.profile_saves())?)
}

/// Gives what the game needs in its environment.
pub fn place(app: &App, run: RunId, plan: &LaunchPlan, profile: &Profile) -> Result<Vec<(String, String)>> {
    let declared = match declared(app, plan) {
        Ok(Some(declared)) => declared,
        Ok(None) => return Ok(Vec::new()),
        // Nothing to point at the first profile's saves: they are where they always were.
        Err(error) if profile.primary => {
            log::warn!("{}", error.words());
            return Ok(Vec::new());
        }
        Err(error) => return Err(error),
    };
    let mut entry = known(&app.profiles.placed)?.get(&declared.key).cloned().unwrap_or_default();
    entry.add(&declared);
    if profile.primary {
        // Also without a ledger: the present edition may have left another profile's places.
        undo(app, &entry)?;
        return forget(app, &declared.key);
    }

    let root = root(app)?;
    fs::metadata(&app.paths.roots().data)?;
    let folder = root.join(profile.id.as_str()).join(&declared.folder);
    fs::create_dir_all(&folder)?;
    let folders = usable_folders(&declared, plan)?;
    if declared.port_folder.is_none() {
        // The text of a pack was checked as it was read. A link on this disk can only be seen now. The folder
        // itself may be one, to the owner's other disk.
        let files = declared.options.iter().map(|wanted| wanted.option.file.as_path());
        for above in files.chain(folders.iter().map(|(path, _)| *path)).filter_map(Path::parent) {
            packs::check_place(app, above)?;
        }
    }

    entry.games.retain(|game| game.run != run);
    entry.games.push(PlacedGame { run, game: plan.game.clone() });
    app.profiles.placed.change(|ledger| {
        ledger.insert(declared.key.clone(), entry);
        Ok(())
    })?;
    crash_point("saves:ledger written");

    let placed = (|| {
        let options = declared.options.iter();
        let options = options.map(|wanted| Ok((wanted.option.clone(), wanted.value_in(&folder)?)));
        let options = options.collect::<Result<Vec<_>>>()?;
        {
            let _alone = packs::settings_alone(app);
            save_options::place(&app.profiles.own_values, &options)?;
        }
        for (path, name) in folders {
            save_folders::place(path, &folder.join(name), &root)?;
        }
        write_empty_save(&declared, plan, &folder)?;
        port_environment(&declared, &folder)
    })();
    if placed.is_err()
        && let Err(error) = release(app, run)
    {
        log::error!("half placed saves are not given back: {}", error.words());
    }
    placed
}

/// The folders to swap, looked at before anything moves.
fn usable_folders<'a>(declared: &'a Declared, plan: &LaunchPlan) -> Result<Vec<(&'a Path, &'a str)>> {
    let mut usable = Vec::new();
    for wanted in &declared.folders {
        let path = wanted.path.as_path();
        // A game that saves by a rename replaces a link to a file, and the save lands in the first profile's.
        if declared.port_folder.is_some() && !path.is_dir() {
            return Err(anyhow::anyhow!(
                "{}: {} is not a folder yet. Start the game once with the first profile",
                plan.game.game_key,
                path.display()
            )
            .into());
        }
        if !wanted.is_optional || path.parent().is_some_and(Path::is_dir) {
            usable.push((path, wanted.name.as_str()));
        }
    }
    if usable.is_empty() && declared.options.is_empty() && declared.port_folder.is_none() {
        let key = &declared.key;
        return Err(anyhow::anyhow!("{key}: none of its folders of saves exists yet: start it once").into());
    }
    Ok(usable)
}

/// Some emulators read the first profile's save, beside the ROM, when a profile has none.
fn write_empty_save(declared: &Declared, plan: &LaunchPlan, folder: &Path) -> Result<()> {
    if let (Some(suffix), PlanKind::Game) = (&declared.empty_save, plan.kind) {
        let save = folder.join(format!("{}{suffix}", text::stem(&plan.game.game_key)));
        if !save.try_exists()? {
            files::write_atomically(&save, b"")?;
        }
    }
    Ok(())
}

fn port_environment(declared: &Declared, folder: &Path) -> Result<Vec<(String, String)>> {
    let Some(port) = &declared.port_folder else { return Ok(Vec::new()) };
    let folder = folder.join(port);
    fs::create_dir_all(&folder)?;
    Ok(vec![("GAMECORE_SAVES_DIR".to_owned(), folder.to_string_lossy().into_owned())])
}

/// One game is over.
pub fn release(app: &App, run: RunId) -> Result<()> {
    keep_only(app, |games| games.iter().filter(|game| game.run != run).cloned().collect())
}

/// Gives back what no game needs any more. All of it is tried; the first error is the answer.
fn keep_only(app: &App, still_there: impl Fn(&[PlacedGame]) -> Vec<PlacedGame>) -> Result<()> {
    let mut answer = Ok(());
    for (key, placed) in known(&app.profiles.placed)?.iter() {
        let games = still_there(&placed.games);
        if games == placed.games && !games.is_empty() {
            continue;
        }
        let undone = if games.is_empty() { undo(app, placed) } else { Ok(()) };
        let is_over = games.is_empty() && undone.is_ok();
        let noted = if is_over {
            forget(app, key).map(drop)
        } else {
            app.profiles.placed.change(|ledger| {
                if let Some(placed) = ledger.get_mut(key) {
                    placed.games = games;
                }
                Ok(())
            })
        };
        answer = answer.and(undone).and(noted);
    }
    answer
}

fn undo(app: &App, placed: &Placed) -> Result<()> {
    let root = root(app)?;
    let mut answer = {
        let _alone = packs::settings_alone(app);
        save_options::give_back(&app.profiles.own_values, &placed.options)
    };
    for folder in &placed.folders {
        answer = answer.and(save_folders::give_back(folder, &root));
    }
    answer
}

fn forget(app: &App, key: &str) -> Result<Vec<(String, String)>> {
    if known(&app.profiles.placed)?.contains_key(key) {
        app.profiles.placed.change(|ledger| {
            ledger.remove(key);
            Ok(())
        })?;
        crash_point("saves:ledger forgotten");
    }
    Ok(Vec::new())
}

impl Placed {
    /// What an older pack placed under the same key stays: it has to be given back too.
    fn add(&mut self, declared: &Declared) {
        for wanted in &declared.options {
            if !self.options.contains(&wanted.option) {
                self.options.push(wanted.option.clone());
            }
        }
        for wanted in &declared.folders {
            if !self.folders.contains(&wanted.path) {
                self.folders.push(wanted.path.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests;
