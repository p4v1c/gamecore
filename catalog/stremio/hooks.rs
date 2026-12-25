//! Stremio with a keyboard for the pad. Its window shows the official web interface, and it can be told where
//! that is: at a relay in this process, which passes it on with one script more.

mod install;
mod migrate;
mod routes;

use std::{
    env,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    time::Duration,
};

use platform::{Os, SessionTools, flatpak_app};

use crate::{
    App,
    foundation::errors::Result,
    packs::{
        Pack,
        code::steam::hooks::client::{family, wait},
        hooks::PackHooks,
    },
};

const IMAGE: &str = "stremio-shell-ng.exe";
const TO_CLOSE: Duration = Duration::from_secs(10);

pub struct Hooks;

impl PackHooks for Hooks {
    fn session(&self, command: &[String]) -> ExitCode {
        let machine = platform::real();
        let tools = &*machine.session_tools;
        let Some((own, args)) = command.split_first() else { return ExitCode::from(2) };
        let mut stremio = Command::new(own);
        stremio.args(args);
        // One at a time: a second one hands over its arguments and leaves, and the window that stays would not
        // be on the relay.
        if machine.capabilities.system == Os::Linux {
            let _ = platform::ask(
                Command::new(own).args(["kill", flatpak_app(args).unwrap_or_default()]),
                TO_CLOSE,
            );
            wait(TO_CLOSE, || !tools.every_process().iter().any(|process| is_flatpak(&process.args)));
            match env::home_dir().map(|home| migrate::bring_account(&home)) {
                Some(Ok(true)) => println!("stremio: the account of before the pad keyboard was brought"),
                Some(Err(error)) => eprintln!("stremio: the former account stays where it is: {error}"),
                _ => {}
            }
            stremio.args(["-u", &format!("{}#/", routes::address())]);
        } else {
            end_running(tools);
            for_windows(&mut stremio, Path::new(own));
        }
        match routes::while_relayed(move || stremio.status()) {
            Ok(status) => ExitCode::from(u8::try_from(status.code().unwrap_or(1)).unwrap_or(1)),
            Err(error) => {
                eprintln!("stremio: {error}");
                ExitCode::from(3)
            }
        }
    }

    fn after_install(&self, app: &App, _pack: &Pack, say: &mut dyn FnMut(&str)) -> Result<()> {
        if app.machine.capabilities.system == Os::Windows { install::install(app, say) } else { Ok(()) }
    }

    fn before_remove(&self, app: &App, _pack: &Pack, _say: &mut dyn FnMut(&str)) -> Result<()> {
        if app.machine.capabilities.system == Os::Windows { install::remove(app) } else { Ok(()) }
    }
}

fn program(app: &App) -> PathBuf {
    app.paths.emulators().join("stremio").join(IMAGE)
}

fn end_running(tools: &dyn SessionTools) {
    for pid in family(&tools.every_process(), IMAGE) {
        tools.end(pid);
    }
}

fn is_flatpak(args: &[String]) -> bool {
    args.iter().any(|arg| arg.contains("libexec/stremio/stremio"))
}

fn for_windows(stremio: &mut Command, program: &Path) {
    stremio.args(["--no-splash", "--webui-url", &routes::address()]);
    // Its own updates come with a window for a mouse.
    stremio.args(["--autoupdater-endpoint", "http://127.0.0.1:1/"]);
    stremio.env_remove("RUST_LOG");
    if let Some(folder) = env::var_os("APPDATA") {
        stremio.env("WEBVIEW2_USER_DATA_FOLDER", Path::new(&folder).join("gamecore-stremio"));
    }
    // Its streaming server refuses a page that is not on the sites of Stremio, that of the relay too, and then
    // no film plays. This is its own switch for that.
    stremio.env("NO_CORS", "1");
    if let Some(folder) = program.parent() {
        stremio.current_dir(folder);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packs::{self, testing};

    #[test]
    fn stremio_opens_on_the_relay() {
        let mut command = Command::new("stremio");
        for_windows(&mut command, Path::new("/emulators/stremio/stremio-shell-ng.exe"));
        let args: Vec<_> = command.get_args().map(|arg| arg.to_string_lossy()).collect();
        assert_eq!(args[..3], ["--no-splash", "--webui-url", "http://127.0.0.1:8098/"]);
        assert!(command.get_envs().any(|(name, value)| name == "NO_CORS" && value.is_some()));
        assert_eq!(command.get_current_dir(), Some(Path::new("/emulators/stremio")));
    }

    #[test]
    fn a_missing_stremio_is_said_before_the_screen_changes() {
        let server = testing::shipped(Os::Windows);
        let app = &server.app;
        let pack = packs::pack(app, &testing::id("stremio")).unwrap();
        let tile = packs::Tile::of_pack(&pack, (program(app).to_string_lossy().into_owned(), String::new()));
        let ask = || packs::launch_plan(app, &tile, None).map(drop).map_err(|error| error.words());
        assert!(ask().unwrap_err().starts_with("Stremio is not installed. Install it in Settings"));
        std::fs::create_dir_all(program(app).parent().unwrap()).unwrap();
        std::fs::write(program(app), "").unwrap();
        ask().unwrap();
    }
}
