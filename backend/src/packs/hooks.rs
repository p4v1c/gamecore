//! What a pack does besides its pads: around a launch, before its games are listed, in the background, after
//! its install. The code is `catalog/<id>/hooks.rs`; a pack that shares an emulator has that of its owner.

use std::{
    collections::BTreeMap,
    env,
    ffi::OsString,
    path::{Path, PathBuf},
    process::ExitCode,
};

use platform::Os;

use super::{LaunchPlan, Pack, PlanKind, code, owner};
use crate::{
    App,
    bios::Outcome,
    controllers::ConnectedPad,
    foundation::{errors::Result, worker::Deadline},
    server::Task,
};

/// `pub struct Hooks;` of a `hooks.rs`. Each one does nothing until the pack writes it. All of them block and
/// run in a worker, but for `background`.
pub trait PackHooks: Sync {
    /// Why this cannot start, in words for a player with a pad. Touches nothing. Asked again just after for a
    /// press that is repeated.
    fn refusal(&self, _app: &App, _plan: &LaunchPlan) -> Option<String> {
        None
    }

    /// The files the program must find when it starts a game. 3 s: later, the game starts without, and only
    /// what is written through the deadline is sure not to come behind it. Gives a remark for the player.
    fn prepare(&self, _app: &App, _plan: &LaunchPlan, _deadline: &Deadline) -> Result<Option<String>> {
        Ok(None)
    }

    /// Changes the command, also while the automatic setup of the pads is off. No file is written here.
    fn command(&self, _app: &App, _plan: &mut LaunchPlan, _pads: &[ConnectedPad]) -> Result<()> {
        Ok(())
    }

    /// With `launch.session`: runs in the place of the program, in a process of its own that must live as long
    /// as the program does. `command`: the program, then its arguments. No server and no `App` here.
    fn session(&self, _command: &[String]) -> ExitCode {
        ExitCode::FAILURE
    }

    /// Brings the folder of games up to date with another library, before it is listed. Called often: it must
    /// cost nothing when nothing has changed.
    fn sync_library(&self, _app: &App, _pack: &Pack, _folder: &Path) -> Result<()> {
        Ok(())
    }

    /// Installs a firmware the player dropped: name in the list of BIOS files, and where it is.
    fn install_firmware(
        &self,
        _app: &App,
        _pack: &Pack,
        _files: &BTreeMap<String, PathBuf>,
        _is_replacing: bool,
    ) -> Result<(Outcome, String)> {
        Ok((Outcome::Failed, NO_FIRMWARE.into()))
    }

    /// What runs as long as the server does, on both systems and also when the emulator is not installed: it
    /// looks by itself whether there is something to do.
    fn background(&self) -> Vec<Task> {
        Vec::new()
    }

    /// The last step of an install, once the settings are written. `say` shows a line on the TV. An error is
    /// shown, and the tile is not added: only for a program that cannot start.
    fn after_install(&self, _app: &App, _pack: &Pack, _say: &mut dyn FnMut(&str)) -> Result<()> {
        Ok(())
    }

    /// Before the program is taken away, with its files. An error stops it.
    fn before_remove(&self, _app: &App, _pack: &Pack, _say: &mut dyn FnMut(&str)) -> Result<()> {
        Ok(())
    }
}

const NO_FIRMWARE: &str = "This console's pack cannot install a firmware.";

/// `None`: this pack, or the one whose emulator it shares, has none.
pub fn hooks(app: &App, pack: &Pack) -> Option<&'static dyn PackHooks> {
    let owner = owner(app, &pack.id)?;
    owner.hooks.then(|| code::hooks(owner.id.as_str())).flatten()
}

/// Every pack's.
pub fn background() -> Vec<Task> {
    code::HOOKS.iter().flat_map(|(_, hooks)| hooks.background()).collect()
}

pub fn install_firmware(
    app: &App,
    pack: &Pack,
    files: &BTreeMap<String, PathBuf>,
    is_replacing: bool,
) -> Result<(Outcome, String)> {
    match hooks(app, pack) {
        Some(hooks) => hooks.install_firmware(app, pack, files, is_replacing),
        None => Ok((Outcome::Failed, NO_FIRMWARE.into())),
    }
}

/// A list a little old is better than none.
pub fn sync_library(app: &App, pack: &Pack, folder: &Path) {
    if let Some(Err(error)) = hooks(app, pack).map(|hooks| hooks.sync_library(app, pack, folder)) {
        log::warn!("{}: its games are not brought up to date: {}", pack.id, error.words());
    }
}

/// With `launch.session`, starts `gamecore session <pack>` in the place of the program. The last change of a
/// plan.
pub fn through_session(app: &App, plan: &mut LaunchPlan) {
    let is_played = matches!(plan.kind, PlanKind::Game | PlanKind::App);
    let is_asked = |pack: &&Pack| is_played && pack.launch.as_ref().is_some_and(|launch| launch.session);
    let Some(owner) = plan.pack.as_deref().filter(is_asked).and_then(|pack| owner(app, &pack.id)) else {
        return;
    };
    let gamecore = match env::current_exe() {
        Ok(gamecore) => gamecore,
        // The program itself then starts: its end may be missed, and the player has his game.
        Err(error) => return log::warn!("{}: started without its session: {error}", owner.id),
    };
    if app.machine.capabilities.system == Os::Windows && plan.folder.is_none() {
        plan.folder = plan.program.parent().map(Path::to_owned);
    }
    let program = std::mem::replace(&mut plan.program, gamecore);
    let before: [OsString; 3] = ["session".into(), owner.id.as_str().into(), program.into()];
    plan.args.splice(..0, before);
}

/// `gamecore session <pack> <program> [arguments]`.
pub fn session_command(args: &[String]) -> ExitCode {
    let found = args.split_first().and_then(|(id, command)| Some((code::hooks(id)?, command)));
    match found {
        Some((hooks, command)) if !command.is_empty() => hooks.session(command),
        _ => {
            eprintln!("usage: gamecore session <pack> <program> [arguments]");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{
        super::{Tile, catalogue::launcher_here, launch_plan, pack, testing},
        *,
    };
    use crate::server::testing::TestServer;

    // A pack whose code this program does not have is refused as it is loaded: only the plan is tried here.
    #[test]
    fn a_session_stands_between_the_player_and_the_program() {
        let server = TestServer::on(Os::Windows);
        testing::write_local(
            &server,
            "store",
            &testing::console("store", json!({"launch": {"path": "/bin/store", "args": "-big"}})),
        );
        let found = pack(&server.app, &testing::id("store")).unwrap();
        let tile = Tile::of_pack(&found, launcher_here(&server.app, &found));
        let mut plan = launch_plan(&server.app, &tile, None).unwrap();
        let before = (plan.program.clone(), plan.args.clone());
        through_session(&server.app, &mut plan);
        assert_eq!((&plan.program, &plan.args), (&before.0, &before.1), "it asks for none");

        let mut with_one = (*found).clone();
        with_one.launch.as_mut().unwrap().session = true;
        plan.pack = Some(with_one.into());
        through_session(&server.app, &mut plan);
        assert_eq!(plan.program, env::current_exe().unwrap());
        assert_eq!(plan.args, ["session", "store", "/bin/store", "-big"]);
        assert_eq!(plan.folder.as_deref(), Some(Path::new("/bin")), "it starts where the program would");
    }

    #[test]
    fn a_pack_without_code_changes_nothing() {
        let server = testing::shipped(Os::Linux);
        let nes = pack(&server.app, &testing::id("nes")).unwrap();
        assert!(hooks(&server.app, &nes).is_none());
        let (outcome, _) = install_firmware(&server.app, &nes, &BTreeMap::new(), false).unwrap();
        assert_eq!(outcome, Outcome::Failed);
        assert_eq!(session_command(&["nes".into(), "/bin/x".into()]), ExitCode::from(2));
    }
}
