//! What the options panel says and does about the settings of one game. Spec 04 §2.3. Everything blocks.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use axum::http::StatusCode;
use platform::LauncherError;
use serde::Serialize;
use serde_json::{Value, json};

use super::{
    game_settings::{Title, pack_of, per_game},
    pack_paths, playtime, presets,
};
use crate::{
    App,
    foundation::{Error, SystemId, errors::Result, paths, worker::Deadline},
    library,
    packs::{self, LaunchPlan, Pack, PlanKind},
};

/// For the file of one game, asked by the player.
const WRITE: Duration = Duration::from_secs(10);

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PresetView<'a> {
    available: bool,
    label: &'a str,
    why: &'a str,
    /// The versions it is for.
    emulator: &'a str,
    emulator_version: Option<&'a str>,
    in_range: bool,
    applied: bool,
    dismissed: bool,
}

/// `rom`: the file name the library lists. A system or a game nobody knows is an answer, not a refusal.
pub fn state(app: &App, system: &SystemId, rom: &str) -> Result<Value> {
    let pack = pack_of(app, system);
    let Some((pack, settings)) = pack.as_ref().and_then(|pack| Some((pack, per_game(pack)?))) else {
        let why = pack.as_ref().and_then(|pack| pack.per_game.as_ref()?.why.as_ref());
        return Ok(json!({"system_id": system, "supported": false, "why": why, "gameId": null,
            "settings": {}, "profile": {"available": false}, "canOpenSettings": false}));
    };
    let title = title(app, system, pack, rom)?;
    let record = title.as_ref().map(Title::record).unwrap_or_default();
    Ok(json!({
        "system_id": system,
        "supported": true,
        "why": null,
        "gameId": title.as_ref().map(|title| &title.id),
        "settings": record.settings,
        "source": record.source,
        "profile": match &title {
            Some(title) => preset_view(app, title)?,
            None => json!({"available": false}),
        },
        "canOpenSettings": settings.settings_args.is_some(),
    }))
}

fn preset_view(app: &App, title: &Title) -> Result<Value> {
    let Some(preset) = title.preset() else { return Ok(json!({"available": false})) };
    let (record, version) = (title.record(), title.version(app));
    Ok(serde_json::to_value(PresetView {
        available: true,
        label: &preset.label,
        why: &preset.why,
        emulator: &preset.emulator,
        emulator_version: version.as_deref(),
        in_range: presets::is_in_range(&preset.emulator, version.as_deref()),
        applied: record.profile_applied.as_ref() == Some(&title.id),
        dismissed: record.dismissed,
    })?)
}

fn title(app: &App, system: &SystemId, pack: &Arc<Pack>, rom: &str) -> Result<Option<Title>> {
    let roms = library::find(app, system).and_then(|tile| tile.roms_path);
    let rom = roms.and_then(|roms| rom_in(app, &roms, rom));
    rom.map_or(Ok(None), |rom| Title::of(app, system, pack, &rom))
}

/// Only a file of this system's folder is opened: a device never answers, and holds the server with it.
fn rom_in(app: &App, roms: &str, rom: &str) -> Option<PathBuf> {
    let roms = app.paths.resolve_data_path(roms).filter(|_| !rom.is_empty())?;
    paths::existing_inside(&roms, rom)
}

/// Takes the shipped settings off this game, or brings them back.
pub fn act_on_preset(app: &App, system: &SystemId, rom: &str, action: &str) -> Result<Value> {
    if !["remove", "restore"].contains(&action) {
        return Err(Error::bad_request("action must be 'remove' or 'restore'"));
    }
    let title = match pack_of(app, system) {
        Some(pack) => title(app, system, &pack, rom)?,
        None => None,
    };
    let title = title.ok_or_else(|| Error::not_found("This game could not be identified"))?;
    if title.preset().is_none() {
        return Err(Error::not_found("No shipped profile for this game"));
    }
    if action == "remove" {
        title.dismiss(app)?
    } else {
        title.bring_back(app, &Deadline::after(WRITE))?
    }
    let mut answer = json!({"ok": true});
    if let (Some(answer), Value::Object(state)) = (answer.as_object_mut(), state(app, system, rom)?) {
        answer.extend(state);
    }
    Ok(answer)
}

/// The emulator's own window, without the game: its settings of one title are in its library.
pub fn window(app: &App, system: &SystemId) -> Result<LaunchPlan> {
    let no_window = || Error::not_found("This emulator has no settings window to open");
    let pack = pack_of(app, system).ok_or_else(no_window)?;
    let args =
        per_game(&pack).and_then(|settings| settings.settings_args.as_deref()).ok_or_else(no_window)?;
    if crate::launch::screen_taken(app) {
        return Err(Error::conflict("A game is already running"));
    }
    let tile = library::find(app, system).ok_or_else(no_window)?;
    let plan = packs::launch_plan(app, &tile, None)?;
    let path = pack.launch.as_ref().and_then(|launch| launch.path.as_deref().map(Path::new));
    let path = path.unwrap_or(&plan.program).to_string_lossy();
    let started = app.machine.programs.launcher(&path, args, &pack_paths::places(app, &pack));
    let started = started.map_err(|error| match error {
        LauncherError::NotInstalled => Error::refused(
            StatusCode::FAILED_DEPENDENCY,
            format!("{} is not installed. Install it in Settings > Emulators & apps.", pack.program_name()),
        ),
        LauncherError::BadArguments => anyhow::anyhow!("{}: settingsArgs {args:?}", pack.id).into(),
    })?;
    let mut plan = LaunchPlan {
        kind: PlanKind::Settings,
        rom: None,
        program: started.program,
        args: started.args.into_iter().map(Into::into).collect(),
        ..plan
    };
    plan.game.game_key = playtime::settings_key(system);
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::testing::TestServer;

    // spec 04 R27
    #[tokio::test]
    async fn a_system_nobody_knows_is_an_answer_and_a_bad_name_is_not() {
        let server = TestServer::start();
        let answer = server.get("/api/pergame/nowhere?rom=a.iso").await;
        assert_eq!(answer.status, 200);
        assert_eq!(
            answer.json(),
            json!({"system_id": "nowhere", "supported": false, "why": null, "gameId": null, "settings": {},
                "profile": {"available": false}, "canOpenSettings": false})
        );
        assert_eq!(server.get("/api/pergame/a%20b").await.status, 400);
        for (path, body, status, detail) in [
            ("profile", json!({"rom": "a", "action": "x"}), 400, "action must be 'remove' or 'restore'"),
            ("profile", json!({"rom": "a", "action": "remove"}), 404, "This game could not be identified"),
            ("open", json!({}), 404, "This emulator has no settings window to open"),
        ] {
            let refused = server.post(&format!("/api/pergame/nowhere/{path}"), body).await;
            assert_eq!((refused.status.as_u16(), &refused.json()["detail"]), (status, &json!(detail)));
        }
    }

    // spec 04 R28
    #[test]
    fn only_a_file_of_the_folder_is_opened() {
        let server = TestServer::start();
        let data = &server.app.paths.roots().data;
        std::fs::create_dir_all(data.join("roms/gc")).unwrap();
        std::fs::write(data.join("roms/gc/a.iso"), "").unwrap();
        std::fs::write(data.join("roms/secret"), "").unwrap();
        let found = |rom: &str| rom_in(&server.app, "roms/gc", rom).is_some();
        assert!(found("a.iso"));
        for bad in
            ["", "../secret", "/dev/null", "/dev/ptmx", "CON", r"\\host\share\a.iso", "C:/a.iso", "b.iso"]
        {
            assert!(!found(bad), "{bad:?}");
        }
    }
}
