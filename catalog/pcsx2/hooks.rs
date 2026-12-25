//! PCSX2 starts with the BIOS its settings name or with none, and only its own menus pick another: one that
//! is there is named before a game.

use std::{fs, path::Path};

use crate::{
    App, bios,
    foundation::{errors::Result, worker::Deadline},
    packs::{LaunchPlan, hooks::PackHooks, ini, pads},
};

/// Of every PlayStation 2 boot ROM.
const SIZE: u64 = 4 << 20;

pub struct Hooks;

impl PackHooks for Hooks {
    fn prepare(&self, app: &App, plan: &LaunchPlan, deadline: &Deadline) -> Result<Option<String>> {
        let Some(pack) = &plan.pack else { return Ok(None) };
        let Some(folder) = bios::folder_of(app, pack) else { return Ok(None) };
        let images = images(&folder);
        pads::edit(app, pack, deadline, |settings| {
            let file = settings.target()?;
            settings.change(&file, |text| Ok(with_bios(text, &folder, &images))).map(drop)
        })?;
        Ok(None)
    }
}

/// In the order of their names.
fn images(folder: &Path) -> Vec<String> {
    let files = fs::read_dir(folder).into_iter().flatten().flatten();
    // `metadata` of the path follows a link, as PCSX2 does.
    let is_image = |path: &Path| fs::metadata(path).is_ok_and(|it| it.is_file() && it.len() == SIZE);
    let images = files.filter(|file| is_image(&file.path()));
    let mut names: Vec<String> = images.filter_map(|file| file.file_name().into_string().ok()).collect();
    names.sort();
    names
}

/// A choice that still exists is the player's.
fn with_bios(text: &str, folder: &Path, images: &[String]) -> String {
    let named = ini::value(text, "Filenames", "BIOS").unwrap_or_default();
    let is_there = !named.is_empty() && folder.join(named).is_file();
    let new = images.first().filter(|_| !is_there);
    new.and_then(|image| ini::set_keys(text, "Filenames", &[("BIOS", image)]))
        .unwrap_or_else(|| text.to_owned())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use platform::Os;

    use super::*;
    use crate::{
        emulators::testing::pretend_installed,
        packs::{
            Tile, config_folder, launch_plan, pack,
            testing::{catalog, id, shipped},
            write_seed,
        },
    };

    #[test]
    fn a_bios_of_another_region_is_named_and_a_choice_that_exists_stays() {
        for system in [Os::Linux, Os::Windows] {
            let server = shipped(system);
            let app = &server.app;
            pretend_installed(app, &id("pcsx2"));
            write_seed(app, &id("pcsx2"), &[]).unwrap();
            let pack = pack(app, &id("pcsx2")).unwrap();
            let file = config_folder(app, &pack).unwrap().join("PCSX2.ini");
            let folder = bios::folder_of(app, &pack).unwrap();
            fs::create_dir_all(&folder).unwrap();
            let row = serde_json::json!({"id": "pcsx2", "path": "/bin/x"});
            let tile: Tile = serde_json::from_value(row).unwrap();
            let plan = launch_plan(app, &tile, Some("/games/a.iso".as_ref())).unwrap();
            let start = || {
                Hooks.prepare(app, &plan, &Deadline::after(Duration::from_secs(60))).unwrap();
                fs::read_to_string(&file).unwrap()
            };
            let put = |name: &str, size| fs::File::create(folder.join(name)).unwrap().set_len(size).unwrap();
            let seed = fs::read_to_string(&file).unwrap();

            put("small.nvm", 1);
            assert_eq!(start(), seed);
            put("usa.bin", SIZE);
            let named = seed.replace("ps2-0150e-20001228.bin", "usa.bin");
            assert!(named != seed && start() == named);
            put("a.bin", SIZE);
            assert_eq!(start(), named);
        }
    }

    /// A Bluetooth pad that sleeps must not leave the game paused: only a keyboard ends that pause.
    #[test]
    fn a_pad_that_leaves_does_not_pause_the_game() {
        for system in ["linux", "windows"] {
            let seed = catalog().join("pcsx2/seed").join(system).join("PCSX2.ini");
            let seed = fs::read_to_string(seed).unwrap();
            assert_eq!(ini::value(&seed, "UI", "PauseOnControllerDisconnection"), Some("false"), "{system}");
        }
    }
}
