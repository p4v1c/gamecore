//! What Ryujinx needs besides its pads: the updates, the DLC and the firmware, which it asks for in windows no
//! pad can answer, and what the player had in Eden.

mod eden;
mod firmware;
mod save_index;
mod title_updates;

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use platform::{Os, files};
use serde_json::{Value, json};

use crate::{
    App,
    bios::Outcome,
    foundation::{errors::Result, worker::Deadline},
    packs::{LaunchPlan, Pack, check_place, config_folder, hooks::PackHooks, owner, settings_alone},
};

/// What Ryujinx is told to look in, by its first settings.
const EXTRAS: &str = "Switch DLC & Updates";
/// The saves of a whole console, at an install: nobody waits for a game.
const FIRST_COPY: Duration = Duration::from_secs(30 * 60);

pub struct Hooks;

impl PackHooks for Hooks {
    /// Ryujinx says it in a window without a pad. The keys and the firmware are asked for by the BIOS check.
    fn refusal(&self, app: &App, plan: &LaunchPlan) -> Option<String> {
        let what = match title_updates::classify(plan.rom.as_ref()?)?.1 {
            title_updates::Extra::Update => "an update",
            title_updates::Extra::Dlc(_) => "a DLC",
        };
        let slash = if app.machine.capabilities.system == Os::Windows { "\\" } else { "/" };
        Some(format!(
            "This file is {what}, not a game. Move it from emu{slash}switch to emu{slash}{EXTRAS}: its game \
             then uses it."
        ))
    }

    fn prepare(&self, app: &App, plan: &LaunchPlan, deadline: &Deadline) -> Result<Option<String>> {
        let Some(ryujinx) = plan.pack.as_ref().and_then(|pack| folder(app, pack)) else { return Ok(None) };
        check_place(app, &ryujinx)?;
        // One that fails takes nothing from the others.
        match title_updates::refresh(&ryujinx, deadline) {
            Ok(notes) => notes.iter().for_each(|note| log::info!("switch: {note}")),
            Err(error) => log::warn!("switch: its updates and DLC are left alone: {}", error.words()),
        }
        if let Err(error) = set_time_zone(app, &ryujinx, deadline) {
            log::warn!("switch: its time zone is left alone: {}", error.words());
        }
        Ok(match eden::import_saves(app, &ryujinx, deadline) {
            Ok(notes) => {
                notes.iter().for_each(|note| log::info!("switch: {}", note.text));
                match notes.iter().filter(|note| note.is_copy).count() {
                    0 => None,
                    1 => Some("Copied 1 Switch save from Eden.".into()),
                    count => Some(format!("Copied {count} Switch saves from Eden.")),
                }
            }
            Err(error) => {
                let why = error.words();
                log::warn!("switch: the saves of Eden are not copied: {why}");
                Some(format!("The saves of Eden are not copied: {why}."))
            }
        })
    }

    /// The folder the refusal names must be there. A firmware put beside the keys, as older versions asked,
    /// goes to `bios/`, which installs it and shows how that went.
    fn sync_library(&self, app: &App, pack: &Pack, _games: &Path) -> Result<()> {
        fs::create_dir_all(app.paths.roms().join(EXTRAS))?;
        let Some(keys) = folder(app, pack).map(|ryujinx| ryujinx.join("system")) else { return Ok(()) };
        for entry in fs::read_dir(keys).into_iter().flatten().flatten() {
            let file = entry.path();
            let to = app.paths.bios().join(entry.file_name());
            if file.extension().is_some_and(|end| end.eq_ignore_ascii_case("zip")) && !to.exists() {
                fs::create_dir_all(app.paths.bios())?;
                files::replace_file(&file, &to)?;
                log::info!("switch: {} moved to {}", file.display(), to.display());
            }
        }
        Ok(())
    }

    fn install_firmware(
        &self,
        app: &App,
        pack: &Pack,
        files: &BTreeMap<String, PathBuf>,
        is_replacing: bool,
    ) -> Result<(Outcome, String)> {
        let Some(ryujinx) = folder(app, pack) else {
            return Ok((Outcome::Failed, "Ryujinx is not installed.".into()));
        };
        check_place(app, &ryujinx)?;
        firmware::install(files, &ryujinx, is_replacing)
    }

    /// Before the first launch, which is refused without the keys. Ryujinx starts without any of this.
    fn after_install(&self, app: &App, pack: &Pack, say: &mut dyn FnMut(&str)) -> Result<()> {
        let Some(ryujinx) = folder(app, pack) else { return Ok(()) };
        check_place(app, &ryujinx)?;
        let deadline = Deadline::after(FIRST_COPY);
        let of_system = eden::import_system_files(app, &ryujinx);
        let updates = title_updates::refresh(&ryujinx, &deadline);
        let saves = eden::import_saves(app, &ryujinx, &deadline);
        let saves = saves.map(|notes| notes.into_iter().map(|note| note.text).collect());
        for done in [of_system, updates, saves] {
            match done {
                Ok(notes) => notes.iter().for_each(|note| say(note)),
                Err(error) => say(&format!("not copied from Eden: {}", error.words())),
            }
        }
        Ok(())
    }
}

/// Ryujinx's own folder, also for the tile that shares it.
fn folder(app: &App, pack: &Pack) -> Option<PathBuf> {
    config_folder(app, owner(app, &pack.id)?.as_ref())
}

/// The first settings say UTC, and a game then shows another hour than the PC. One the player chose stays.
fn set_time_zone(app: &App, ryujinx: &Path, deadline: &Deadline) -> Result<()> {
    let zone = jiff::tz::TimeZone::system();
    let Some(zone) = zone.iana_name().filter(|zone| !matches!(*zone, "UTC" | "Etc/UTC" | "Etc/Unknown"))
    else {
        return Ok(());
    };
    let path = ryujinx.join("Config.json");
    let _alone = settings_alone(app);
    let Some(mut config) = read_json(&path)? else { return Ok(()) };
    if config.get("system_time_zone") != Some(&json!("UTC")) {
        return Ok(());
    }
    if let Some(config) = config.as_object_mut() {
        config.insert("system_time_zone".into(), json!(zone));
    }
    write_json(&path, &config, deadline)?;
    Ok(())
}

/// `None`: there is no such file. One that cannot be read is an error.
fn read_json(path: &Path) -> Result<Option<Value>> {
    match files::read_shared(path) {
        Ok(text) => Ok(Some(
            serde_json::from_slice(&text).map_err(|error| anyhow::anyhow!("{}: {error}", path.display()))?,
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(anyhow::anyhow!("{}: {error}", path.display()).into()),
    }
}

/// `false`: it was too late.
fn write_json(path: &Path, value: &Value, deadline: &Deadline) -> Result<bool> {
    let text = serde_json::to_string_pretty(value).map_err(anyhow::Error::from)? + "\n";
    let written = deadline.commit(|| {
        fs::create_dir_all(path.parent().unwrap_or(path))?;
        files::write_atomically(path, text.as_bytes())
    });
    Ok(written.transpose()?.is_some())
}

#[cfg(test)]
mod tests {
    use sha2::{Digest, Sha256};

    use super::*;
    use crate::{
        packs::{
            Tile, launch_plan, launcher_here, pack,
            testing::{id, shipped},
        },
        server::testing::TestServer,
    };

    const LONG: Duration = Duration::from_secs(60);

    fn plan(server: &TestServer, tile: &str, rom: &Path) -> LaunchPlan {
        let pack = pack(&server.app, &id(tile)).unwrap();
        let tile = Tile::of_pack(&pack, launcher_here(&server.app, &pack));
        launch_plan(&server.app, &tile, Some(rom)).unwrap()
    }

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        files::write_atomically(path, text.as_bytes()).unwrap();
    }

    #[test]
    fn an_update_among_the_games_says_where_it_goes_and_the_folder_is_there() {
        for (system, folder) in
            [(Os::Linux, "emu/Switch DLC & Updates"), (Os::Windows, "emu\\Switch DLC & Updates")]
        {
            let server = shipped(system);
            crate::emulators::testing::pretend_installed(&server.app, &id("switch"));
            let rom = server.app.paths.roms().join("switch/x.nsp");
            let refused = |names: &[&str]| {
                title_updates::tests::nsp(&rom, names);
                Hooks.refusal(&server.app, &plan(&server, "switch", &rom))
            };
            let update = refused(&["a.nca", title_updates::tests::UPDATE_TICKET]).unwrap();
            assert!(update.contains("is an update") && update.contains(folder), "{update}");
            assert!(refused(&["a.nca", title_updates::tests::DLC_TICKET]).unwrap().contains("is a DLC"));
            assert_eq!(refused(&["a.nca", "b.cnmt.nca"]), None);

            let pack = pack(&server.app, &id("switch")).unwrap();
            Hooks.sync_library(&server.app, &pack, &server.app.paths.roms().join("switch")).unwrap();
            assert!(server.app.paths.roms().join(EXTRAS).is_dir());
            let seed = fs::read_to_string(crate::packs::testing::catalog().join("switch/seed/Config.json"));
            assert!(seed.unwrap().contains(&format!("\"@GAMECORE_DATA@/emu/{EXTRAS}\"")));
        }
    }

    #[test]
    fn a_firmware_beside_the_keys_goes_where_firmwares_are_installed() {
        let server = shipped(Os::Windows);
        let app = &server.app;
        // The tile of the former name shares the emulator.
        for tile in ["switch", "ryujinx"] {
            let pack = pack(app, &id(tile)).unwrap();
            let keys = folder(app, &pack).unwrap().join("system");
            write(&keys.join("prod.keys"), "");
            write(&keys.join(format!("{tile}.zip")), "a firmware");
            Hooks.sync_library(app, &pack, Path::new("")).unwrap();
            assert!(keys.join("prod.keys").exists() && !keys.join(format!("{tile}.zip")).exists());
            assert!(app.paths.bios().join(format!("{tile}.zip")).is_file());
        }
    }

    #[test]
    fn a_game_starts_with_its_updates_at_the_hour_of_the_pc_and_with_the_saves_of_eden() {
        let server = shipped(Os::Linux);
        let app = &server.app;
        crate::emulators::testing::pretend_installed(app, &id("switch"));
        crate::packs::write_seed(app, &id("switch"), &[]).unwrap();
        let plan = plan(&server, "ryujinx", Path::new("/roms/x.xci"));
        let ryujinx = folder(app, plan.pack.as_ref().unwrap()).unwrap();
        let update = app.paths.roms().join(EXTRAS).join("u.nsp");
        title_updates::tests::nsp(&update, &[title_updates::tests::UPDATE_TICKET]);
        let eden = app.paths.roots().home.join(".var/app/dev.eden_emu.eden/data/eden");
        write(&eden.join("keys/prod.keys"), "the keys");
        write(&eden.join("nand/system/Contents/registered/0a.nca/00"), "nca");
        let save = "nand/user/save/0000000000000000/00000000000000000000000000000000/0100152000022000/x";
        write(&eden.join(save), "a save");

        let prepare = || Hooks.prepare(app, &plan, &Deadline::after(LONG)).unwrap();
        server.pc().refuse("programs", true);
        assert!(prepare().unwrap().starts_with("The saves of Eden are not copied"), "nobody knows what runs");
        server.pc().refuse("programs", false);
        assert_eq!(prepare().unwrap(), "Copied 1 Switch save from Eden.");
        assert_eq!(prepare(), None);
        assert!(ryujinx.join("games/0100152000022000/updates.json").is_file());
        let config = read_json(&ryujinx.join("Config.json")).unwrap().unwrap();
        if let Some(zone) = jiff::tz::TimeZone::system().iana_name().filter(|zone| *zone != "Etc/Unknown") {
            assert_eq!(
                config["system_time_zone"].as_str().unwrap().trim_start_matches("Etc/"),
                zone.trim_start_matches("Etc/")
            );
        }

        let mut said = Vec::new();
        Hooks
            .after_install(app, plan.pack.as_ref().unwrap(), &mut |line| said.push(line.to_owned()))
            .unwrap();
        assert_eq!(fs::read(ryujinx.join("system/prod.keys")).unwrap(), b"the keys");
        assert!(ryujinx.join("bis/system/Contents/registered/0a.nca/00").is_file(), "{said:?}");
        write(&eden.join("keys/prod.keys"), "others");
        Hooks
            .after_install(app, plan.pack.as_ref().unwrap(), &mut |line| said.push(line.to_owned()))
            .unwrap();
        assert_eq!(fs::read(ryujinx.join("system/prod.keys")).unwrap(), b"the keys");
        assert!(said.last().unwrap().contains("Ryujinx has its own"), "{said:?}");
    }

    /// A native port needs no emulator, no key and no firmware, whatever the pack of its tile asks for.
    #[tokio::test]
    async fn a_port_starts_where_a_game_is_refused() {
        for (system, port) in [(Os::Linux, "Zelda.sh"), (Os::Windows, "Zelda.cmd")] {
            for console in ["switch", "rpcs3", "ryujinx", "switch2"] {
                let server = shipped(system);
                // Written here: a new grid is not given the tile of the former name of the Switch.
                let pack = pack(&server.app, &id(console)).unwrap();
                let tile = Tile::of_pack(&pack, launcher_here(&server.app, &pack));
                write(&server.app.paths.config_file("systems.json"), &json!([tile]).to_string());
                let games = server.app.paths.roms().join(console);
                write(&games.join("a.xci"), "a game");
                let text = "rem allowed";
                write(&games.join(port), text);
                let sum: String = Sha256::digest(text).iter().map(|byte| format!("{byte:02x}")).collect();
                let allowed = json!({ format!("{console}/{port}").to_lowercase(): sum });
                write(&server.app.paths.config_file("native-ports.json"), &allowed.to_string());
                let start = async |name: &str| {
                    let body = json!({"system_id": console, "rom_path": games.join(name)});
                    let answer = server.post("/api/games/launch", body).await;
                    (answer.status.as_u16(), answer.json())
                };
                let (status, why) = start("a.xci").await;
                assert!((400..500).contains(&status), "{console}: {status} {why}");
                let (status, why) = start(port).await;
                assert_eq!(status, 200, "{console}: {why}");
            }
        }
    }
}
