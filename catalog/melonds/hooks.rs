//! melonDS: the DS files it must name, who plays, and the program that runs beside it (`session.rs`).

mod pointers;
mod session;
mod system_files;

use std::{env, fs, path::Path, process::ExitCode, sync::LazyLock};

use platform::{Os, files};
use regex::Regex;
use serde::{Deserialize, Serialize};

use super::pads::instances;
use crate::{
    App, bios,
    controllers::{self, ConnectedPad},
    foundation::{errors::Result, worker::Deadline},
    packs::{LaunchPlan, Pack, PlanKind, config_folder, hooks::PackHooks, ini, pads},
};

/// What the server tells the session, as JSON in its environment.
const JOB: &str = "GAMECORE_MELONDS";
/// The menus of a Qt program are told to others only with this one.
const MENUS_ARE_TOLD: &str = "QT_LINUX_ACCESSIBILITY_ALWAYS_ON";
/// What a game takes for a save that was never written.
const ERASED: u8 = 0xff;

#[derive(Debug, Default, Serialize, Deserialize)]
struct Job {
    /// `melonDS.toml`.
    config: String,
    /// `None`: melonDS alone.
    rom: Option<String>,
    /// The pad of each player, by `pad_name`.
    players: Vec<String>,
    /// The names of the buttons of the pads SDL does not know.
    mappings: Option<String>,
}

/// The same in the server and in the session, whose numbers of the pads differ.
fn pad_name(pad: &platform::PadInfo) -> String {
    pad.address.clone().unwrap_or_else(|| pad.path.clone())
}

pub struct Hooks;

impl PackHooks for Hooks {
    fn prepare(&self, app: &App, plan: &LaunchPlan, deadline: &Deadline) -> Result<Option<String>> {
        let (Some(pack), Some(rom)) = (&plan.pack, &plan.rom) else { return Ok(None) };
        let pads = controllers::pads(app);
        let players = instances::players(plan, &pads).len();
        let folder = bios::folder_of(app, pack);
        let is_windows = app.machine.capabilities.system == Os::Windows;
        pads::edit(app, pack, deadline, |settings| {
            if players < 2 {
                instances::give_back(settings)?;
            }
            let target = settings.target()?;
            settings.change(&target, |text| {
                let mut text = match (&folder, config_folder(app, pack)) {
                    (Some(files), Some(config)) => system_files::name_them(text, &config, files),
                    _ => text.to_owned(),
                };
                // melonDS writes `false` for good when somebody closes the second window. L3 needs it.
                if is_windows
                    && players < 2
                    && let Some(new) = ini::set_keys(&text, "Instance0.Window1", &[("Enabled", "true")])
                {
                    text = new;
                }
                if !is_typed(is_windows, players, rom) {
                    text = with_recent(&text, rom);
                }
                Ok(text)
            })?;
            Ok(())
        })?;
        if let Some(config) = config_folder(app, pack) {
            let text = files::read_shared(&config.join(session::CONFIG)).unwrap_or_default();
            blank_saves(rom, players, &String::from_utf8_lossy(&text), deadline)?;
        }
        Ok(None)
    }

    fn command(&self, app: &App, plan: &mut LaunchPlan, pads: &[ConnectedPad]) -> Result<()> {
        if !matches!(plan.kind, PlanKind::Game | PlanKind::App) {
            return Ok(());
        }
        let Some(config) = plan.pack.as_deref().and_then(|pack: &Pack| config_folder(app, pack)) else {
            return Ok(());
        };
        let text = |path: &Path| path.to_string_lossy().into_owned();
        let job = Job {
            config: text(&config.join(session::CONFIG)),
            rom: plan.rom.as_deref().map(text),
            players: instances::players(plan, pads).iter().map(|pad| pad_name(&pad.device)).collect(),
            mappings: controllers::mapping_file(app).as_deref().map(text),
        };
        plan.env.set.push((JOB.into(), serde_json::to_string(&job)?.into()));
        plan.env.set.push((MENUS_ARE_TOLD.into(), "1".into()));
        Ok(())
    }

    fn session(&self, command: &[String]) -> ExitCode {
        let job = env::var(JOB).ok().and_then(|job| serde_json::from_str(&job).ok());
        session::run(&platform::real(), command, &job.unwrap_or_default())
    }
}

/// Whether melonDS may open the game from its command line. Not for several players, whose windows find their
/// places before any game. Nor with an accent on Windows, where it reads the line in the wrong alphabet and
/// "the file does not exist": its list of recent games has no such limit.
fn is_typed(is_windows: bool, players: usize, rom: &Path) -> bool {
    players < 2 && (!is_windows || rom.to_string_lossy().is_ascii())
}

/// The whole list, which takes several lines when it is long.
static RECENT: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r#"(?m)^RecentROM = \[(?:[^"'\]]|"(?:[^"\\]|\\.)*"|'[^']*')*\]\r?\n?"#).ok());

/// The game as the only recent one. The others mean nothing without a mouse.
fn with_recent(text: &str, rom: &Path) -> String {
    // The strings of JSON are strings of TOML.
    let name = serde_json::Value::from(rom.to_string_lossy());
    let others = RECENT.as_ref().map_or(text.into(), |list| list.replacen(text, 1, ""));
    format!("RecentROM = [{name}]\n{others}")
}

/// Gives players 2 to 4 an empty save where they have none: melonDS would give them a copy of player 1's, who
/// is far in the game. One that is there is never touched. Not for an archive, whose save is named after the
/// file inside.
fn blank_saves(rom: &Path, players: usize, config: &str, deadline: &Deadline) -> Result<()> {
    if !rom.extension().is_some_and(|kind| kind.eq_ignore_ascii_case("nds")) {
        return Ok(());
    }
    let (Some(beside), Some(stem)) = (rom.parent(), rom.file_stem()) else { return Ok(()) };
    let name = format!("{}.sav", stem.to_string_lossy());
    for player in 2..=players {
        let chosen = ini::value(config, &format!("Instance{}", player - 1), "SaveFilePath")
            .and_then(system_files::text_of)
            .filter(|folder| !folder.is_empty());
        let folder = chosen.map_or_else(|| beside.to_owned(), Into::into);
        let (first, mine) = (folder.join(&name), folder.join(format!("{name}.{player}")));
        // What cannot be looked at may be there.
        if mine.try_exists().unwrap_or(true) || !first.is_file() {
            continue;
        }
        let size = usize::try_from(fs::metadata(&first)?.len()).unwrap_or_default();
        deadline.commit(|| files::write_atomically(&mine, &vec![ERASED; size])).transpose()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{path::PathBuf, time::Duration};

    use platform::Os;
    use serde_json::json;

    use super::*;
    use crate::{
        emulators::testing::pretend_installed,
        packs::{
            Tile, launch_plan, launcher_here,
            pads::{
                renumber,
                scenarios::{DS4, LONG, Played, Step, XBOX},
            },
        },
    };

    const FILE: &str = session::CONFIG;

    struct Pc {
        played: Played,
        rom: PathBuf,
        _roms: tempfile::TempDir,
    }

    impl Pc {
        fn on(system: Os, rom: &str) -> Self {
            let played = Played::on("melonds", system);
            pretend_installed(&played.server.app, &played.pack.id);
            let roms = tempfile::tempdir().unwrap();
            let rom = roms.path().join(rom);
            fs::write(&rom, b"rom").unwrap();
            Self { played, rom, _roms: roms }
        }

        fn plan(&self) -> LaunchPlan {
            let app = &self.played.server.app;
            let tile = Tile::of_pack(&self.played.pack, launcher_here(app, &self.played.pack));
            launch_plan(app, &tile, Some(&self.rom)).unwrap()
        }

        /// What a launch writes for these pads.
        fn start(&self, pads: &[ConnectedPad]) -> String {
            let app = &self.played.server.app;
            let until = Deadline::after(LONG);
            Hooks.prepare(app, &self.plan(), &until).unwrap();
            renumber(app, &self.plan(), pads, &until).unwrap();
            self.played.text(FILE)
        }
    }

    fn of<'t>(text: &'t str, header: &str, key: &str) -> &'t str {
        ini::value(text, header, key).unwrap_or_else(|| panic!("no {key} in {header}"))
    }

    #[test]
    fn each_player_has_an_instance_and_one_alone_gets_his_settings_back() {
        for system in [Os::Linux, Os::Windows] {
            let mut pc = Pc::on(system, "Kart.nds");
            pc.played.step(&Step::Set(1, &DS4, 0));
            pc.played.step(&Step::Set(3, &XBOX, 0));
            let (first, second) = (pc.played.pad(1, &DS4, 0), pc.played.pad(3, &XBOX, 0));
            let alone = pc.start(std::slice::from_ref(&first));
            // The order of the pads is no matter, nor the hole between their numbers.
            let text = pc.start(&[second.clone(), first.clone()]);
            assert_eq!(
                (of(&text, "Instance0", "JoystickID"), of(&text, "Instance1", "JoystickID")),
                ("0", "1")
            );
            for instance in ["Instance0", "Instance1"] {
                let part = |part: &str, key: &str| of(&text, &format!("{instance}.{part}"), key).to_owned();
                assert_eq!(part("Keyboard", "HK_FullscreenToggle"), instances::F11);
                assert_eq!(
                    (part("Window0", "ScreenSizing"), part("Window1", "ScreenSizing")),
                    ("4".into(), "5".into())
                );
                assert_eq!(
                    (part("Window1", "Enabled"), part("Window0", "ScreenAspectTop")),
                    ("true".into(), "0".into())
                );
            }
            // The shoulders of each pad, as SDL numbers them.
            assert_eq!(of(&text, "Instance0.Joystick", "L"), "9");
            assert_eq!(of(&text, "Instance1.Joystick", "L"), "6");
            assert!(ini::section(&text, "Instance2").is_none());
            assert_eq!(pc.start(&[second, first.clone()]), text, "twice is once");

            let back = pc.start(&[first]);
            let solo = |text: &str| {
                ["", ".Keyboard", ".Joystick", ".Window0", ".Window1"].map(|part| {
                    ini::body(text, &format!("Instance0{part}")).unwrap_or_default().trim().to_owned()
                })
            };
            let same = |text: &str| {
                let mut parts = solo(text);
                // A key that was not there has the value melonDS takes without it.
                parts[3] = of(text, "Instance0.Window0", "ScreenSizing").to_owned();
                parts[4] = of(text, "Instance0.Window1", "Enabled").to_owned();
                parts
            };
            assert_eq!(same(&back), same(&alone), "{system:?}");
        }
    }

    #[test]
    fn a_first_instance_an_old_version_left_shared_is_put_right() {
        let pc = Pc::on(Os::Linux, "Kart.nds");
        let folder = config_folder(&pc.played.server.app, &pc.played.pack).unwrap();
        let shared = [("Window0", "4"), ("Window1", "5")].iter().flat_map(|(window, sizing)| {
            let header = format!("Instance0.{window}");
            [
                (header.clone(), "Enabled".into(), "true".into()),
                (header, "ScreenSizing".into(), (*sizing).into()),
            ]
        });
        let text = instances::with_options(&pc.played.text(FILE), shared.collect());
        files::write_atomically(&folder.join(FILE), text.as_bytes()).unwrap();
        let text = pc.start(&[]);
        assert_eq!(of(&text, "Instance0.Window0", "ScreenSizing"), "0");
        assert_eq!(of(&text, "Instance0.Window1", "Enabled"), "false");
    }

    #[test]
    fn a_mapping_made_by_hand_is_used_for_player_2_too() {
        let mut pc = Pc::on(Os::Linux, "Kart.nds");
        pc.played.step(&Step::Set(1, &DS4, 0));
        pc.played.step(&Step::Set(2, &XBOX, 0));
        let folder = pc.played.server.app.paths.config_file("controller-snapshots").join("melonds");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("045e_02fd.snap"), "[Instance0.Joystick]\nA = 77\n").unwrap();
        let text = pc.start(&[pc.played.pad(1, &DS4, 0), pc.played.pad(2, &XBOX, 0)]);
        assert_eq!(ini::body(&text, "Instance1.Joystick").unwrap().trim(), "A = 77");
    }

    #[test]
    fn the_session_is_told_who_plays() {
        let mut pc = Pc::on(Os::Linux, "Kart.nds");
        pc.played.step(&Step::Set(2, &XBOX, 0));
        let mut plan = pc.plan();
        let before = plan.args.clone();
        Hooks.command(&pc.played.server.app, &mut plan, &[pc.played.pad(2, &XBOX, 0)]).unwrap();
        assert_eq!(plan.args, before);
        let set = |name: &str| plan.env.set.iter().find(|(key, _)| key == name).unwrap().1.clone();
        let job: Job = serde_json::from_str(set(JOB).to_str().unwrap()).unwrap();
        assert_eq!(job.players, ["02:00:00:00:00:02"]);
        assert!(job.config.ends_with(FILE) && job.rom.unwrap().ends_with("Kart.nds"));
        assert_eq!(set(MENUS_ARE_TOLD), "1");
    }

    #[test]
    fn the_game_replaces_the_recent_ones_and_nothing_else() {
        let old = "A = 1\nRecentROM = [\n  \"/a ].nds\",\n  '/b.nds'\n]\nB = [1]\n";
        let new = with_recent(old, Path::new("/é \"x\".nds"));
        assert_eq!(new, "RecentROM = [\"/é \\\"x\\\".nds\"]\nA = 1\nB = [1]\n");
        assert_eq!(with_recent(&new, Path::new("/c.nds")), "RecentROM = [\"/c.nds\"]\nA = 1\nB = [1]\n");
        assert!(is_typed(true, 1, Path::new("/a.nds")) && !is_typed(true, 1, Path::new("/é.nds")));
        assert!(is_typed(false, 1, Path::new("/é.nds")) && !is_typed(false, 2, Path::new("/a.nds")));
    }

    #[test]
    fn a_new_player_gets_an_empty_save_and_no_save_is_ever_touched() {
        let folder = tempfile::tempdir().unwrap();
        let (rom, own) = (folder.path().join("Kart.nds"), folder.path().join("robin"));
        let at = |name: &str| folder.path().join(name);
        fs::create_dir(&own).unwrap();
        let config = format!("[Instance2]\nSaveFilePath = {}\n", json!(own.to_string_lossy()));
        let until = Deadline::after(LONG);
        blank_saves(&rom, 4, &config, &until).unwrap();
        assert!(!at("Kart.sav.2").exists(), "player 1 has none: melonDS makes them all new");
        fs::write(at("Kart.sav"), [1, 2, 3]).unwrap();
        fs::write(at("Kart.sav.4"), [9]).unwrap();
        blank_saves(&rom, 4, &config, &until).unwrap();
        assert_eq!(fs::read(at("Kart.sav.2")).unwrap(), [0xff; 3]);
        assert!(!at("Kart.sav.3").exists() && !own.join("Kart.sav.3").exists(), "his folder has none");
        assert_eq!(
            (fs::read(at("Kart.sav")).unwrap(), fs::read(at("Kart.sav.4")).unwrap()),
            (vec![1, 2, 3], vec![9])
        );
        fs::remove_file(at("Kart.sav.2")).unwrap();
        blank_saves(&rom, 2, "", &Deadline::after(Duration::ZERO)).unwrap();
        assert!(!at("Kart.sav.2").exists(), "too late");
        blank_saves(&at("Kart.zip"), 2, "", &until).unwrap();
        assert!(!at("Kart.sav.2").exists());
    }

    #[test]
    fn the_files_of_a_ds_are_named_once_they_are_there() {
        let pc = Pc::on(Os::Windows, "Kart.nds");
        let app = &pc.played.server.app;
        let folder = bios::folder_of(app, &pc.played.pack).unwrap();
        fs::create_dir_all(&folder).unwrap();
        for name in ["bios7.bin", "bios9.bin"] {
            fs::write(folder.join(name), b"x").unwrap();
        }
        let text = pc.start(&[]);
        assert_eq!(of(&text, "Emu", "ExternalBIOSEnable"), "false", "two of three");
        let named = system_files::text_of(of(&text, "DS", "BIOS7Path")).unwrap();
        assert_eq!(Path::new(&named), folder.join("bios7.bin"));
        fs::write(folder.join("firmware.bin"), b"x").unwrap();
        let text = pc.start(&[]);
        assert_eq!(of(&text, "Emu", "ExternalBIOSEnable"), "true");
        // Switched off by the owner, and a file of his own.
        fs::write(folder.join("mine.bin"), b"x").unwrap();
        let mine = text.replace("ExternalBIOSEnable = true", "ExternalBIOSEnable = false");
        let mine = ini::set_keys(&mine, "DS", &[("BIOS7Path", "\"mine.bin\"")]).unwrap();
        files::write_atomically(&folder.join(FILE), mine.as_bytes()).unwrap();
        assert_eq!(pc.start(&[]), mine);
    }

    // A port lies among the games and is started alone, melonDS or not.
    #[test]
    fn nothing_here_stops_a_port() {
        let pc = Pc::on(Os::Linux, "Kart.nds");
        let app = &pc.played.server.app;
        let mut plan = pc.plan();
        plan.kind = PlanKind::Port;
        assert_eq!(Hooks.refusal(app, &plan), None);
        assert!(bios::launch_blocker(app, &pc.played.pack.id).is_none());
        assert!(pc.played.pack.bios.as_ref().unwrap().files.iter().all(|file| !file.required));
        let before = plan.args.clone();
        Hooks.command(app, &mut plan, &[]).unwrap();
        crate::packs::through_session(app, &mut plan);
        assert_eq!((plan.args, plan.env.set.len()), (before, 0));
    }
}
