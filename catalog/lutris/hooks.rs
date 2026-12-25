//! The PC: on Linux the games of Lutris, on Windows those of Steam, Epic and GOG with the player's shortcuts.
//! The files of the folder follow them, and each game is followed until it ends. Ports are not touched.

mod entries;
mod linux_session;
mod names;
mod places;
mod proton;
mod settings;
mod shortcuts;
mod stores;
mod windows_session;

use std::{
    path::Path,
    process::ExitCode,
    sync::{Mutex, PoisonError},
};

use platform::Os;

use crate::{
    App,
    foundation::{errors::Result, text},
    packs::{Install, LaunchPlan, Pack, code::steam::hooks::client, hooks::PackHooks},
    ports,
    server::Task,
};

/// Two listings at once would take the same names.
static ALONE: Mutex<()> = Mutex::new(());

pub struct Hooks;

impl PackHooks for Hooks {
    fn refusal(&self, app: &App, plan: &LaunchPlan) -> Option<String> {
        let file = plan.rom.as_deref().filter(|_| app.machine.capabilities.system == Os::Windows)?;
        let name = file.file_name()?.to_string_lossy().into_owned();
        let name = text::stem(&name);
        // Whether a program may start is asked for every console.
        if file.extension().is_some_and(|suffix| suffix.eq_ignore_ascii_case("lnk")) {
            return None;
        }
        let Some(shortcut) = shortcuts::Shortcut::read(file) else {
            return Some(format!("{name} is not a shortcut to a Steam, Epic or Ubisoft game."));
        };
        let installers = &*app.machine.installers;
        if shortcut.url.starts_with("steam:") && client::find(installers).is_none() {
            return Some(format!("Steam is not installed, and {name} needs it."));
        }
        let game = stores::find(installers, &shortcut.id);
        let is_away = game.is_none_or(|game| stores::is_unplugged(&game.folder));
        (!shortcut.id.is_empty() && is_away)
            .then(|| format!("{name} is no longer installed, or its drive is not plugged in."))
    }

    fn session(&self, command: &[String]) -> ExitCode {
        let machine = platform::real();
        match (machine.capabilities.system, command.last()) {
            (Os::Linux, _) => linux_session::run(&machine, command),
            (Os::Windows, Some(file)) => windows_session::run(&machine, Path::new(file)),
            (Os::Windows, None) => ExitCode::from(2),
        }
    }

    fn sync_library(&self, app: &App, pack: &Pack, folder: &Path) -> Result<()> {
        let _alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
        if app.machine.capabilities.system == Os::Windows {
            shortcuts::rename_new_ones(folder, |path| ports::is_known(app, path));
            return shortcuts::sync(folder, &stores::every_store(&*app.machine.installers));
        }
        let Some(Install::Flatpak { app_ids }) = &pack.install else { return Ok(()) };
        let home = &app.paths.roots().home;
        let found = app_ids.iter().map(|id| places::Places::of(home, id)).find(|it| it.library().is_file());
        // Nothing is known without a library: every file stays.
        let Some(places) = found else { return Ok(()) };
        let games = entries::installed(&places.library()).map_err(anyhow::Error::from)?;
        entries::sync(folder, &app.paths.covers().join(pack.id.as_str()), &places, &games)
    }

    fn background(&self) -> Vec<Task> {
        vec![Task::new("the PC games", proton::keep_ready)]
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::json;

    use super::*;
    use crate::{
        library,
        packs::{self, testing},
    };

    #[test]
    fn windows_says_what_is_missing_before_the_screen_changes() {
        let server = testing::shipped(Os::Windows);
        let app = &server.app;
        let pack = packs::pack(app, &testing::id("lutris")).unwrap();
        let tile = packs::Tile::of_pack(&pack, ("/bin/gamecore".into(), "session lutris".into()));
        let folder = app.paths.roots().data.join("emu/lutris");
        fs::create_dir_all(&folder).unwrap();
        let ask = |text: &str| {
            let file = folder.join("Portal.url");
            fs::write(&file, text).unwrap();
            let plan = packs::launch_plan(app, &tile, Some(&file)).unwrap();
            Hooks.refusal(app, &plan)
        };
        let steam = "[InternetShortcut]\nURL=steam://rungameid/620\n";
        assert_eq!(
            ask("[InternetShortcut]\nURL=file:///x.exe\n").unwrap(),
            "Portal is not a shortcut to a Steam, Epic or Ubisoft game."
        );
        assert_eq!(ask(steam).unwrap(), "Steam is not installed, and Portal needs it.");
        let program = app.paths.roots().data.join("Steam/steam.exe");
        fs::create_dir_all(program.parent().unwrap()).unwrap();
        fs::write(&program, "").unwrap();
        let told = json!({"hive": "User", "key": client::KEY, "name": "SteamExe", "value": program});
        app.machine.fake.as_ref().unwrap().happen("registry", &told).unwrap();
        assert_eq!(ask(steam), None);
        assert_eq!(
            ask(&format!("{steam}[GameCore]\nId=steam:620\n")).unwrap(),
            "Portal is no longer installed, or its drive is not plugged in."
        );
    }

    /// `docs/architecture/ports.md`: the folder of this console holds native ports too.
    #[test]
    fn the_games_of_lutris_are_listed_beside_a_port() {
        let server = testing::shipped(Os::Linux);
        let app = &server.app;
        packs::add_tiles(app, &[testing::id("lutris")]).unwrap();
        let folder = app.paths.roots().data.join("emu/lutris");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("Celeste.sh"), "#!/bin/sh\n").unwrap();
        let places = places::Places::of(&app.paths.roots().home, "net.lutris.Lutris");
        entries::tests::library(&places.library(), &[(3, "Hades", "hades", true)]);
        let pack = packs::pack(app, &testing::id("lutris")).unwrap();
        Hooks.sync_library(app, &pack, &folder).unwrap();
        assert!(folder.join("Hades.lutris").is_file() && folder.join("Celeste.sh").is_file());
        let games = library::list(app, &crate::foundation::SystemId::from(&pack.id)).unwrap();
        assert!(games.iter().any(|game| game.display_name.contains("Hades")));
    }
}
