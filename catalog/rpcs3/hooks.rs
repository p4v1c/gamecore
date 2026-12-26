//! What RPCS3 needs besides its pads: its firmware, the settings it recommends, and the two lists it downloads
//! only from its own window.

mod databases;
mod firmware;
mod recommended;
mod settings_text;

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use platform::{Launcher, Os, files};
use recommended::Files;

use crate::{
    App,
    bios::Outcome,
    foundation::{PackId, errors::Result, worker::Deadline},
    library,
    packs::{
        LaunchPlan, Pack, check_place, config_folder, hooks::PackHooks, launcher_here, merge::app_ids, pack,
        places, settings_alone,
    },
    server::Task,
};

const UPDATE: &str = "PS3UPDAT.PUP";
/// Seconds on a PC, minutes on an old disk. One that was cut is done again.
const INSTALL: Duration = Duration::from_secs(30 * 60);

pub struct Hooks;

impl PackHooks for Hooks {
    fn prepare(&self, app: &App, plan: &LaunchPlan, deadline: &Deadline) -> Result<Option<String>> {
        let (Some(rom), Some((_, folder))) = (&plan.rom, config_of(app)) else { return Ok(None) };
        let Some(tile) = library::find(app, &plan.game.system_id) else { return Ok(None) };
        let Some(serial) = library::ids(app, &tile, rom).game_id.filter(|id| is_serial(id)) else {
            return Ok(None);
        };
        let settings = folder.join(match app.machine.capabilities.system {
            Os::Linux => "",
            Os::Windows => "config",
        });
        let custom = settings.join(format!("custom_configs/config_{serial}.yml"));
        check_place(app, custom.parent().unwrap_or(&settings))?;
        let former = app.paths.roots().home.join(".local/share/gamecore/rpcs3-smart/owned.json");
        let files = Files {
            custom: &custom,
            base: &settings.join("config.yml"),
            database: &folder.join("GuiConfigs/config_database.dat"),
            memory: &app.paths.config_file("rpcs3-smart.json"),
            former_memory: &former,
        };
        let _alone = settings_alone(app);
        recommended::merge(&files, &serial, deadline)
    }

    /// An update put beside the program, as an older version for Windows asked, goes to `bios/`: that installs
    /// it, and shows how it went.
    fn sync_library(&self, app: &App, _pack: &Pack, _games: &Path) -> Result<()> {
        let Some((_, folder)) = config_of(app) else { return Ok(()) };
        let (beside, dropped) = (folder.join(UPDATE), app.paths.bios().join(UPDATE));
        if beside.is_file() && !dropped.exists() {
            fs::create_dir_all(app.paths.bios())?;
            files::replace_file(&beside, &dropped)?;
        }
        Ok(())
    }

    fn install_firmware(
        &self,
        app: &App,
        _pack: &Pack,
        files: &BTreeMap<String, PathBuf>,
        is_replacing: bool,
    ) -> Result<(Outcome, String)> {
        let not_installed = || Ok((Outcome::Failed, "RPCS3 is not installed.".to_owned()));
        let (Some(update), Some((pack, folder))) = (files.get(UPDATE), config_of(app)) else {
            return not_installed();
        };
        let Some(launcher) = launcher_of(app, &pack) else { return not_installed() };
        check_place(app, &folder)?;
        let run = || {
            let copy = visible(app, &folder);
            let result = (|| {
                if let Some(copy) = &copy {
                    recommended::make_folder_of(copy)?;
                    remove(copy)?;
                    files::copy_file(update, copy)?;
                } else {
                    // RPCS3 opens its log before it makes the folder: a first run would leave none.
                    fs::create_dir_all(folder.join("log"))?;
                }
                let mut launcher = launcher.clone();
                let update = copy.as_ref().unwrap_or(update).to_string_lossy().into_owned();
                launcher.args.extend(["--headless".into(), "--installfw".into(), update]);
                Ok(app.machine.programs.run_unseen(&launcher, INSTALL).map_err(Into::into))
            })();
            if let Some(copy) = &copy {
                remove(copy)?;
            }
            result
        };
        firmware::install(update, &folder, is_replacing, &run)
    }

    fn background(&self) -> Vec<Task> {
        vec![Task::new("RPCS3's lists", databases::keep_fresh)]
    }
}

/// The pack and its folder: `rpcs3.exe` is in it on Windows.
fn config_of(app: &App) -> Option<(Arc<Pack>, PathBuf)> {
    let pack = pack(app, &PackId::parse("rpcs3")?)?;
    let folder = config_folder(app, &pack)?;
    Some((pack, folder))
}

/// RPCS3 without what makes it play a game.
fn launcher_of(app: &App, pack: &Pack) -> Option<Launcher> {
    let (path, args) = launcher_here(app, pack);
    let mut launcher = app.machine.programs.launcher(&path, &args, &places(app, app_ids(pack))).ok()?;
    launcher.args.retain(|word| !matches!(word.as_str(), "--fullscreen" | "--no-gui"));
    Some(launcher)
}

/// Where a Flatpak surely sees a file: its own folder. `None`: it sees them all.
fn visible(app: &App, folder: &Path) -> Option<PathBuf> {
    let of_app = folder.parent()?.parent()?;
    (app.machine.capabilities.system == Os::Linux).then(|| of_app.join("cache/gamecore").join(UPDATE))
}

fn remove(file: &Path) -> Result<()> {
    match fs::remove_file(file) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

/// `BLES00932`: it names a file.
fn is_serial(id: &str) -> bool {
    id.len() == 9
        && id.bytes().take(4).all(|sign| sign.is_ascii_uppercase())
        && id.bytes().skip(4).all(|sign| sign.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{
        emulators::testing::pretend_installed,
        packs::{
            Tile, launch_plan,
            testing::{id, shipped},
        },
        server::testing::TestServer,
    };

    const DEMONS_SOULS: &str = "BLES00932";

    fn write(path: &Path, bytes: &[u8]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        files::write_atomically(path, bytes).unwrap();
    }

    /// `PARAM.SFO` with the serial alone.
    fn sfo(serial: &str) -> Vec<u8> {
        let mut bytes = b"\0PSF".to_vec();
        for number in [0x101_u32, 36, 48, 1, 0x0204_0000, 10, 16, 0] {
            bytes.extend(number.to_le_bytes());
        }
        bytes.extend(b"TITLE_ID\0\0\0\0");
        bytes.extend(serial.bytes());
        bytes.resize(64, 0);
        bytes
    }

    fn with_game(system: Os) -> (TestServer, PathBuf) {
        let server = shipped(system);
        let app = &server.app;
        pretend_installed(app, &id("rpcs3"));
        crate::packs::write_seed(app, &id("rpcs3"), &[]).unwrap();
        crate::packs::add_tiles(app, &[id("rpcs3")]).unwrap();
        let game = app.paths.roms().join("rpcs3/Demon's Souls");
        write(&game.join("PS3_GAME/PARAM.SFO"), &sfo(DEMONS_SOULS));
        let config = "Video:\n  Write Color Buffers: true\nCore:\n  SPU Block Size: Mega\n";
        let database = json!({"games": {DEMONS_SOULS: {"config": config}}}).to_string();
        write(&config_of(app).unwrap().1.join("GuiConfigs/config_database.dat"), database.as_bytes());
        (server, game)
    }

    /// The preset makes the file, which stops RPCS3 from applying its own recommendation: it must carry it.
    #[test]
    fn a_preset_and_the_recommendation_go_in_the_file_rpcs3_reads() {
        for (system, custom) in [(Os::Linux, "custom_configs"), (Os::Windows, "config/custom_configs")] {
            let (server, game) = with_game(system);
            let app = &server.app;
            let (pack, folder) = config_of(app).unwrap();
            let custom = folder.join(custom).join(format!("config_{DEMONS_SOULS}.yml"));
            let tile = Tile::of_pack(&pack, launcher_here(app, &pack));
            let plan = launch_plan(app, &tile, Some(&game)).unwrap();
            let deadline = Deadline::after(Duration::from_secs(60));
            assert_eq!(Hooks.prepare(app, &plan, &deadline).unwrap(), None);
            assert!(!custom.exists(), "without a file RPCS3 does it");

            crate::profiles::apply_game_settings(app, &plan, &deadline).unwrap();
            let notice = Hooks.prepare(app, &plan, &deadline).unwrap();
            assert_eq!(notice.unwrap(), "RPCS3: 1 recommended setting applied");
            let text = fs::read_to_string(&custom).unwrap();
            assert!(
                text.contains("  Write Color Buffers: true\n") && text.contains("  SPU Block Size: Mega"),
                "{text}"
            );
        }
    }

    #[test]
    fn a_firmware_is_installed_by_rpcs3_without_a_window() {
        for system in [Os::Linux, Os::Windows] {
            let (server, _) = with_game(system);
            let app = &server.app;
            let (pack, folder) = config_of(app).unwrap();
            // Put beside the program, it is dropped for the player.
            write(&folder.join(UPDATE), &firmware::tests::update("4.90"));
            Hooks.sync_library(app, &pack, Path::new("")).unwrap();
            assert!(!folder.join(UPDATE).exists());
            let dropped = app.paths.bios().join(UPDATE);
            let files = BTreeMap::from([(UPDATE.to_owned(), dropped.clone())]);
            let (outcome, why) = Hooks.install_firmware(app, &pack, &files, false).unwrap();
            assert_eq!(outcome, Outcome::Failed, "the RPCS3 of a fake PC writes nothing: {why}");
            assert!(dropped.is_file(), "the file of the player is only read");
            let calls = server.pc().calls();
            let call = calls.iter().find(|call| call.contains("--installfw")).unwrap();
            let (wanted, update) = match system {
                Os::Linux => ("lib/rpcs3 --headless --installfw ", visible(app, &folder).unwrap()),
                Os::Windows => ("rpcs3.exe --allow-any-location --headless --installfw ", dropped),
            };
            assert!(call.ends_with(&format!("{wanted}{}", update.display())), "{call}");
            assert!(system == Os::Windows || !update.exists(), "the copy is taken away");
        }
    }
}
