//! Steam. Linux has its Flatpak and needs nothing of this.

pub mod client;
mod install;

use std::{io, process::Command, process::ExitCode};

use platform::Os;

use crate::{
    App,
    foundation::errors::Result,
    packs::{LaunchPlan, Pack, hooks::PackHooks},
};

pub struct Hooks;

impl PackHooks for Hooks {
    fn refusal(&self, app: &App, _plan: &LaunchPlan) -> Option<String> {
        let is_missing = app.machine.capabilities.system == Os::Windows
            && client::find(&*app.machine.installers).is_none();
        is_missing.then(|| "Steam is not installed. Install it in Settings > Emulators & apps.".into())
    }

    /// Windows: as long as Steam runs. `command` is what a fresh one starts with.
    fn session(&self, command: &[String]) -> ExitCode {
        let machine = platform::real();
        let Some(program) = client::find(&*machine.installers) else {
            eprintln!("steam: it is not installed");
            return ExitCode::from(2);
        };
        let start = |args: &[&str]| -> io::Result<()> {
            println!("steam: {}", args.join(" "));
            Command::new(&program).args(args).spawn().map(drop)
        };
        let args: Vec<&str> = command.iter().map(String::as_str).collect();
        match (client::Steam { tools: &*machine.session_tools, start: &start }).play(&args) {
            Ok(true) => ExitCode::SUCCESS,
            Ok(false) => {
                eprintln!("steam: the one that was running did not close");
                ExitCode::from(3)
            }
            Err(error) => {
                eprintln!("steam: {error}");
                ExitCode::from(2)
            }
        }
    }

    fn after_install(&self, app: &App, _pack: &Pack, say: &mut dyn FnMut(&str)) -> Result<()> {
        if app.machine.capabilities.system == Os::Windows { install::install(app, say) } else { Ok(()) }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::packs::testing::{id, shipped};

    const URL: &str = "https://cdn.akamai.steamstatic.com/client/installer/SteamSetup.exe";

    fn install(signer: &str) -> (std::result::Result<(), String>, Vec<String>, bool) {
        let server = shipped(Os::Windows);
        let app = &server.app;
        let steam = app.paths.emulators().join("Steam/steam.exe");
        let pc = app.machine.fake.as_ref().unwrap();
        let told = json!({"hive": "User", "key": client::KEY, "name": "SteamExe", "value": steam});
        pc.happen("registry", &told).unwrap();
        pc.happen("installer", &json!({"signer": signer, "makes": steam})).unwrap();
        app.emulators.web.tell(URL, vec![Ok(b"MZ setup".to_vec())]);
        let pack = crate::packs::pack(app, &id("steam")).unwrap();
        let mut said = Vec::new();
        let done = Hooks.after_install(app, &pack, &mut |line| said.push(line.to_owned()));
        let calls = pc.calls().into_iter().filter(|call| call.starts_with("installers: ")).collect();
        (done.map_err(|error| error.words()), calls, steam.is_file())
    }

    #[test]
    fn only_an_installer_signed_by_valve_runs() {
        let (done, calls, is_there) = install("Valve Corp.");
        assert_eq!(done, Ok(()));
        assert!(is_there);
        assert_eq!(
            calls,
            [
                "installers: run SteamSetup.exe /S",
                "installers: run unseen steam.exe -silent",
                r"installers: forget Software\Microsoft\Windows\CurrentVersion\Run Steam"
            ]
        );
        let (done, calls, _) = install("Valve Corporation");
        assert_eq!(done, Err("SteamSetup.exe is not signed by Valve Corp. but by Valve Corporation".into()));
        assert!(calls.is_empty());
    }

    #[test]
    fn a_missing_steam_is_said_before_the_screen_changes() {
        let server = shipped(Os::Windows);
        let app = &server.app;
        let pack = crate::packs::pack(app, &id("steam")).unwrap();
        let launch = pack.launch.clone().unwrap();
        assert_eq!(launch.path.as_deref(), Some("@GAMECORE_PATH@/bin/gamecore.exe"));
        assert!(launch.args.starts_with("session steam "));
        let tile = crate::packs::Tile::of_pack(&pack, (launch.path.unwrap(), launch.args));
        let plan = crate::packs::launch_plan(app, &tile, None).unwrap();
        assert!(Hooks.refusal(app, &plan).unwrap().starts_with("Steam is not installed."));
    }
}
