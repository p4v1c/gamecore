//! Everything needed to start one program, decided before anything is touched.

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    sync::Arc,
};

use axum::http::StatusCode;
use platform::{EnvChange, LauncherError, Os, files, split_words};
use serde_json::Value;

use super::{LaunchKind, Pack, Tile, TileFullscreen, merge::app_ids, pack, places};
use crate::{
    App,
    emulators::{self, ProgramState},
    foundation::{Error, GameKey, PackId, errors::Result},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanKind {
    Game,
    App,
    Port,
    /// The emulator's own window, opened to change the settings of one game.
    Settings,
}

/// How the emulator of a tile starts this game, or the program itself for an application. What the owner
/// wrote in the tile is what starts. Blocks.
///
/// # Errors
/// 424: the emulator is not installed, in the player's words. 503: the owner's own program is not there.
pub fn launch_plan(app: &App, tile: &Tile, rom: Option<&Path>) -> Result<LaunchPlan> {
    let pack = PackId::parse(&tile.id.as_str().to_lowercase()).and_then(|id| pack(app, &id));
    if let Some(pack) = &pack {
        check_installed(app, tile, pack)?;
    }
    let places = places(app, pack.as_deref().map_or(&[], app_ids));
    let launcher =
        app.machine.programs.launcher(&tile.path, &tile.args, &places).map_err(|error| {
            match (error, &pack) {
                (LauncherError::NotInstalled, Some(pack)) if is_of_pack(app, tile, pack) => {
                    not_installed(pack)
                }
                (LauncherError::NotInstalled, _) => {
                    Error::unavailable(format!("{}: cannot start '{}' — not installed", tile.id, tile.path))
                }
                (LauncherError::BadArguments, _) => Error::unavailable(format!(
                    "{}: cannot start '{}' — a quote is not closed in its arguments",
                    tile.id, tile.path
                )),
            }
        })?;
    let launch = pack.as_ref().and_then(|pack| pack.launch.as_ref());
    let is_retroarch = launch.is_some_and(|launch| launch.kind == LaunchKind::Retroarch);
    let is_windows = app.machine.capabilities.system == Os::Windows;
    let written = |path: &Path| match is_retroarch && is_windows {
        true => for_retroarch(path),
        false => path.as_os_str().to_owned(),
    };
    let mut args: Vec<OsString> = launcher.args.iter().map(|word| written(Path::new(word))).collect();
    args.extend(rom.map(written));

    let mut env = EnvChange::default();
    if is_retroarch {
        env.set.push(match app.machine.capabilities.system {
            Os::Linux => {
                let bios = app.paths.roots().home.join(".config/gamecore-retroarch/system");
                ("LIBRETRO_SYSTEM_DIRECTORY".into(), bios.into())
            }
            // Else the DualShock 4 is misread by the interface once the game is over.
            Os::Windows => ("SDL_JOYSTICK_HIDAPI_PS4_RUMBLE".into(), "0".into()),
        });
    }
    let name = rom.and_then(Path::file_name).map(|name| name.to_string_lossy().into_owned());
    let emulator = pack.as_ref().filter(|_| !tile.is_app()).and_then(|pack| pack.emulator_name.clone());
    Ok(LaunchPlan {
        game: GameKey { game_key: name.unwrap_or_else(|| tile.id.to_string()), system_id: tile.id.clone() },
        kind: if tile.is_app() { PlanKind::App } else { PlanKind::Game },
        label: emulator.unwrap_or_else(|| tile.label.clone()),
        rom: rom.map(Path::to_owned),
        program: launcher.program,
        args,
        env,
        folder: None,
        // The pack decides: a tile made before the pack asked for it would keep the server's rights.
        as_user: match launch {
            Some(launch) => launch.as_user,
            None => tile.others.get("asUser").and_then(Value::as_bool).unwrap_or(false),
        },
        fullscreen: tile.fullscreen.clone(),
        port: None,
        pack,
    })
}

/// Says in the player's words what is missing, before anything is touched.
fn check_installed(app: &App, tile: &Tile, pack: &Pack) -> Result<()> {
    if pack.ports_only {
        let detail = format!("{} runs native ports only. There is no emulator to start.", pack.label);
        return Err(Error::refused(StatusCode::FAILED_DEPENDENCY, detail));
    }
    // RetroArch may be there without the core of this console.
    let is_missing =
        is_of_pack(app, tile, pack) && emulators::program_state(app, &pack.id) == ProgramState::Missing;
    if is_missing { Err(not_installed(pack)) } else { Ok(()) }
}

/// Whether the tile starts what the pack installs. Nothing is said of a program the owner put there, such as
/// a native one the pack prefers, nor of one that Wine starts from another folder: the Xenia of the Linux
/// edition in Python.
fn is_of_pack(app: &App, tile: &Tile, pack: &Pack) -> bool {
    let place = |text: &str| app.machine.programs.expand(text, &places(app, app_ids(pack)));
    let (path, args) = pack.launcher(app.machine.capabilities.system);
    let installed = split_words(&args, false).and_then(|words| words.into_iter().next());
    let is_elsewhere = installed
        .filter(|word| word.starts_with("@EMULATORS@"))
        .is_some_and(|word| !place(&tile.args).contains(&place(&word)));
    // The code of a pack may be what installs it.
    (pack.install.is_some() || pack.hooks)
        && !is_elsewhere
        && files::path_identity(Path::new(&place(&tile.path)))
            == files::path_identity(Path::new(&place(&path)))
}

fn not_installed(pack: &Pack) -> Error {
    let name = pack.emulator_name.as_ref().unwrap_or(&pack.label);
    let detail = format!("{name} is not installed. Install it in Settings > Emulators & apps.");
    Error::refused(StatusCode::FAILED_DEPENDENCY, detail)
}

/// RetroArch for Windows opens no folder with an accent, and calls the saves after the file: the folder gets
/// its short name, the file keeps its own.
fn for_retroarch(word: &Path) -> OsString {
    match (word.is_absolute(), word.parent(), word.file_name()) {
        (true, Some(folder), Some(name)) => {
            let path = Path::new(&files::path_for_emulator(folder)).join(name);
            path.components().collect::<PathBuf>().into()
        }
        _ => word.into(),
    }
}

/// Made by `packs::launch_plan` or `ports::plan`. `launch` completes the environment and starts it.
#[derive(Debug, Clone)]
pub struct LaunchPlan {
    pub game: GameKey,
    pub kind: PlanKind,
    /// The name for sentences: `PCSX2`, `YouTube`.
    pub label: String,
    /// `None`: a tile the owner added by hand.
    pub pack: Option<Arc<Pack>>,
    pub rom: Option<PathBuf>,
    pub program: PathBuf,
    /// With the ROM as the last one.
    pub args: Vec<OsString>,
    /// What the program needs, but not what `launch` gives to every game.
    pub env: EnvChange,
    /// `None`: the program's own folder on Windows, the server's on Linux.
    pub folder: Option<PathBuf>,
    /// Windows: with the player's rights, not the server's.
    pub as_user: bool,
    pub fullscreen: Option<TileFullscreen>,
    pub port: Option<PortScript>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortScript {
    pub path: PathBuf,
    /// Windows: of the text that was allowed. Checked again as it starts.
    pub sha256: Option<[u8; 32]>,
    /// Folders of its `gamecore-saves:` lines, in their order.
    pub saves: Vec<PathBuf>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{
        super::{
            launcher_here,
            testing::{console, id, shipped, write_local},
        },
        *,
    };
    use crate::{emulators::testing::pretend_installed, server::testing::TestServer};

    fn tile(server: &TestServer, id_: &str) -> Tile {
        let pack = pack(&server.app, &id(id_)).unwrap();
        Tile::of_pack(&pack, launcher_here(&server.app, &pack))
    }

    fn refusal(result: Result<LaunchPlan>) -> (StatusCode, String) {
        match result.unwrap_err() {
            Error::Refused { status, detail } => (status, detail),
            other => panic!("{other:?}"),
        }
    }

    fn words(plan: &LaunchPlan) -> Vec<String> {
        plan.args.iter().map(|word| word.to_string_lossy().into_owned()).collect()
    }

    // spec 05 R13
    #[test]
    fn retroarch_is_started_by_itself_with_the_rom_last() {
        let server = shipped(Os::Linux);
        pretend_installed(&server.app, &id("nes"));
        let home = server.app.paths.roots().home.display().to_string();
        let plan = launch_plan(&server.app, &tile(&server, "nes"), Some(Path::new("/roms/A b.nes"))).unwrap();
        assert_eq!(plan.program, Path::new("/usr/bin/retroarch"));
        let settings = format!("{home}/.config/gamecore-retroarch/nes.cfg");
        let core = "/usr/lib/libretro/mesen_libretro.so";
        assert_eq!(
            words(&plan),
            ["--config", &settings, "--libretro", core, "--fullscreen", "/roms/A b.nes"]
        );
        let bios = Path::new(&home).join(".config/gamecore-retroarch/system");
        assert_eq!(plan.env.set, [("LIBRETRO_SYSTEM_DIRECTORY".into(), bios.into_os_string())]);
        assert_eq!((plan.game.game_key.as_str(), plan.label.as_str()), ("A b.nes", "RetroArch / mesen"));
    }

    #[test]
    fn retroarch_of_windows_has_its_own_environment() {
        let server = shipped(Os::Windows);
        pretend_installed(&server.app, &id("nes"));
        let plan = launch_plan(&server.app, &tile(&server, "nes"), Some(Path::new("/roms/A b.nes"))).unwrap();
        assert_eq!(plan.program, server.app.paths.emulators().join("retroarch/retroarch.exe"));
        assert_eq!(plan.env.set, [("SDL_JOYSTICK_HIDAPI_PS4_RUMBLE".into(), "0".into())]);
        assert_eq!(words(&plan).last().unwrap(), "/roms/A b.nes");
    }

    // spec 05 R11
    #[test]
    fn what_is_not_installed_is_said_in_the_words_of_the_player() {
        let server = shipped(Os::Windows);
        let mut ppsspp = tile(&server, "ppsspp");
        let (status, detail) = refusal(launch_plan(&server.app, &ppsspp, None));
        assert_eq!(status, 424);
        assert_eq!(detail, "PPSSPP is not installed. Install it in Settings > Emulators & apps.");

        ppsspp.path = server.app.paths.emulators().join("mine.exe").to_string_lossy().into_owned();
        let (status, detail) = refusal(launch_plan(&server.app, &ppsspp, None));
        assert_eq!(status, 503);
        assert_eq!(detail, format!("ppsspp: cannot start '{}' — not installed", ppsspp.path));

        write_local(
            &server,
            "ports",
            &console("ports", json!({"portsOnly": true, "launch": null, "roms": {}})),
        );
        let (status, detail) = refusal(launch_plan(&server.app, &tile(&server, "ports"), None));
        assert_eq!(status, 424);
        assert_eq!(detail, "ports runs native ports only. There is no emulator to start.");
    }

    // spec 07 R25; spec 05 R15
    #[test]
    fn the_pack_decides_with_whose_rights_and_the_owner_what_starts() {
        let server = TestServer::start();
        let more = json!({"launch": {"path": "/bin/x", "asUser": true}});
        write_local(&server, "x", &console("x", more));
        let mut row = tile(&server, "x");
        row.args = "--mine 'a b'".into();
        let plan = launch_plan(&server.app, &row, None).unwrap();
        assert!(plan.as_user);
        assert_eq!(words(&plan), ["--mine", "a b"]);
        assert_eq!(plan.game.game_key, "x");

        row.args = "'a".into();
        assert_eq!(refusal(launch_plan(&server.app, &row, None)).0, 503);
        let own: Tile = serde_json::from_value(
            json!({"id": "own", "kind": "app", "label": "Own", "path": "/bin/own", "args": "", "asUser": true}),
        )
        .unwrap();
        let plan = launch_plan(&server.app, &own, None).unwrap();
        assert_eq!((plan.as_user, plan.kind, plan.label.as_str()), (true, PlanKind::App, "Own"));
    }
}
