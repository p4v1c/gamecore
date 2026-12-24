//! What the types of a pack cannot say. A pack that breaks one of these is not loaded.

use platform::Os;
use regex::Regex;

use super::{Install, Instances, LaunchKind, Pack, PackKind, PadBehaviour, ProfileSaves, Roms};

/// Folders of a player with Windows that hold programs of the start menu and scripts of PowerShell.
const LOADED_BY_WINDOWS: [&str; 2] = ["appdata", "documents"];
/// Folders of the player's where a program may keep its settings.
const SETTINGS_OF_HOME: [&str; 2] = ["@HOME@/.config/", "@HOME@/.local/share/"];
/// Names in them whose files are run or loaded when the session starts, or by Flatpak.
const RUN_BY_THE_SESSION: [&str; 8] = [
    "applications",
    "autostart",
    "dbus-1",
    "environment.d",
    "flatpak",
    "plasma-workspace",
    "systemd",
    "xdg-desktop-portal",
];

impl Pack {
    /// What is wrong in it, each with its field.
    pub fn faults(&self, system: Os) -> Vec<String> {
        let mut faults = Faults(Vec::new());
        faults.check(!self.label.is_empty() && !self.platform.is_empty(), "label, platform: empty");
        faults.check(is_color(&self.color), "color: not #rrggbb");
        self.check_kind(&mut faults);
        if let Some(roms) = &self.roms {
            check_roms(roms, &mut faults);
        }
        self.check_launch(&mut faults);
        self.check_places(system, &mut faults);
        self.check_pads(&mut faults);
        self.check_game_settings(&mut faults);
        self.check_behaviours(&mut faults);
        faults.0
    }

    fn check_kind(&self, faults: &mut Faults) {
        match self.kind {
            PackKind::Emulator => {
                faults.check(self.roms.is_some(), "roms: missing");
                faults.check(self.per_game.is_some(), "perGame: missing");
            }
            PackKind::App => {
                let has_games = self.roms.is_some() || self.per_game.is_some() || self.ports_only;
                faults.check(!has_games, "roms, perGame, portsOnly: not for an application");
            }
        }
        if self.ports_only {
            let is_bare = self.install.is_none()
                && self.launch.is_none()
                && self.bios.is_none()
                && self.profile_saves.is_none();
            faults.check(is_bare, "portsOnly: goes without install, launch, bios and profileSaves");
            let lists_nothing =
                self.roms.as_ref().is_none_or(|roms| roms.extensions.is_empty() && !roms.scan_dirs);
            faults.check(lists_nothing, "portsOnly: roms.extensions is empty, scanDirs false");
        } else {
            faults.check(self.launch.is_some(), "launch: missing");
        }
    }

    fn check_launch(&self, faults: &mut Faults) {
        let Some(launch) = &self.launch else { return };
        let is_text = |text: &Option<String>| text.as_ref().is_some_and(|text| !text.is_empty());
        match launch.kind {
            LaunchKind::Program => {
                faults.check(is_text(&launch.path), "launch.path: missing");
                let is_other = launch.core.is_some() || launch.config.is_some();
                faults.check(!is_other, "launch.core, launch.config: only with kind retroarch");
            }
            LaunchKind::Retroarch => {
                let is_whole = is_text(&launch.core)
                    && launch.config.as_deref().is_some_and(is_inside)
                    && self.config.is_some();
                faults.check(is_whole, "launch: kind retroarch needs core, config and config.dest");
                let is_other = launch.path.is_some() || !launch.args.is_empty();
                faults.check(!is_other, "launch.path, launch.args: not with kind retroarch");
            }
        }
        if let Some(fullscreen) = &launch.fullscreen {
            faults.check(!fullscreen.wm_class.is_empty(), "launch.fullscreen.wmClass: empty");
            let seconds = fullscreen.timeout_sec.unwrap_or(45);
            faults.check((1..=300).contains(&seconds), "launch.fullscreen.timeoutSec: 1 to 300");
        }
        if let Some(ready) = &launch.ready {
            let signs = [ready.log.is_some(), !ready.wm_class.is_empty(), ready.title.is_some()];
            let is_one = signs.iter().filter(|sign| **sign).count() == 1;
            faults.check(is_one, "launch.ready: exactly one of log, wmClass, title");
            faults.check(ready.log.is_some() == ready.pattern.is_some(), "launch.ready: log goes with match");
            let seconds = ready.timeout_sec.unwrap_or(5);
            faults.check((5..=600).contains(&seconds), "launch.ready.timeoutSec: 5 to 600");
            let seconds = ready.hand_over_sec.unwrap_or(2);
            faults.check((2..=60).contains(&seconds), "launch.ready.handOverSec: 2 to 60");
            faults.pattern("launch.ready.match", ready.pattern.as_deref());
            faults.pattern("launch.ready.title", ready.title.as_deref());
        }
        if let Some(save) = &launch.late_save {
            faults.pattern("launch.lateSave.held", Some(&save.held));
            faults.pattern("launch.lateSave.written", Some(&save.written));
        }
    }

    /// The folders GameCore writes in for this pack: they name one of an emulator, and nothing above it.
    fn check_places(&self, system: Os, faults: &mut Faults) {
        let place = |text: &str| is_place(text, system);
        if let Some(config) = &self.config {
            faults.check(place(&config.dest), "config.dest: not a settings folder of an emulator");
            let native = config.native_dest.as_deref().is_none_or(place);
            faults.check(native, "config.nativeDest: not a settings folder of an emulator");
        }
        if let Some(bios) = &self.bios {
            let folders =
                [Some(&bios.dir), bios.native_dir.as_ref(), bios.firmware.as_ref().map(|it| &it.dir)];
            let are_places = folders.into_iter().flatten().all(|folder| place(folder));
            faults.check(are_places, "bios: a folder that is not one of an emulator");
            faults.check(
                bios.files.iter().all(|file| is_inside(&file.file)),
                "bios.files: a file outside bios.dir",
            );
        }
        if let Some(path) = self.per_game.as_ref().and_then(|settings| settings.path.as_deref()) {
            faults.check(
                path.contains("@GAMEID@") && place(path),
                "perGame.path: @GAMEID@ in a settings folder",
            );
        }
        if let Some(ProfileSaves::Placed(saves)) = &self.profile_saves {
            let paths = saves.keys.iter().map(|key| &key.path).chain(saves.dirs.iter().map(|dir| &dir.path));
            faults.check(
                paths.flatten().all(|path| place(path)),
                "profileSaves: a path that is not one of an emulator",
            );
        }
        match &self.install {
            Some(Install::GithubAsset { dest, .. }) => {
                faults.check(is_inside(dest), "install.dest: not relative")
            }
            Some(Install::GithubArchive { dest, entrypoint, .. }) => {
                faults.check(
                    is_inside(dest) && is_inside(entrypoint),
                    "install.dest, entrypoint: not relative",
                );
            }
            Some(Install::Github { program, .. } | Install::Url { program, .. }) => {
                let is_folder = is_inside(&program.dir) && !program.dir.contains('/');
                faults.check(is_folder, "install.dir: not the name of a folder");
                let kept = program.keep.iter().chain(&program.portable).chain([&program.entry]);
                faults.check(
                    // `user/` is a folder.
                    kept.into_iter().all(|name| is_inside(name.strip_suffix('/').unwrap_or(name))),
                    "install: a file outside install.dir",
                );
            }
            Some(Install::Flatpak { app_ids }) => {
                let is_id =
                    |id: &String| !id.starts_with('-') && !id.contains(['/', ' ']) && id.contains('.');
                faults.check(
                    !app_ids.is_empty() && app_ids.iter().all(is_id),
                    "install.appIds: not Flatpak ids",
                );
            }
            Some(Install::Pacman { packages }) => {
                let is_name = |name: &String| !name.is_empty() && !name.starts_with('-');
                faults.check(
                    !packages.is_empty() && packages.iter().all(is_name),
                    "install.packages: not names",
                );
            }
            Some(Install::Retroarch { .. } | Install::Stremio {}) | None => {}
        }
    }

    fn check_pads(&self, faults: &mut Faults) {
        for device in &self.usb {
            let is_id = device.vid_pid.split_once(':').is_some_and(|(vendor, product)| {
                [vendor, product].iter().all(|id| {
                    id.len() == 4 && id.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
                })
            });
            faults.check(is_id, "usb.vidPid: not vvvv:pppp in lower case");
        }
        let Some(pads) = &self.controllers else { return };
        faults.check(pads.max_players <= 4, "controllers.maxPlayers: 0 to 4");
        faults
            .check(pads.target.iter().all(|file| is_inside(file)), "controllers.target: outside config.dest");
        faults
            .check(pads.target.is_empty() || self.config.is_some(), "controllers.target: needs config.dest");
        let first = pads.multitap.as_ref().map_or(2, |multitap| multitap.from_player);
        faults.check((2..=4).contains(&first), "controllers.multitap.fromPlayer: 2 to 4");
    }

    /// Names the format has a place for, and no code yet: said when the pack is loaded, never at a launch.
    fn check_behaviours(&self, faults: &mut Faults) {
        let strategy = self.controllers.as_ref().map(|pads| pads.strategy);
        let is_written = matches!(strategy, None | Some(PadBehaviour::None | PadBehaviour::Retroarch));
        faults.check(is_written, "controllers.strategy: not in this version");
        if let Some(launch) = &self.launch {
            faults.check(launch.prepare.is_empty(), "launch.prepare: not in this version");
            faults.check(launch.requires.is_empty(), "launch.requires: not in this version");
            faults.check(launch.session.is_none(), "launch.session: not in this version");
            faults.check(launch.instances == Instances::One, "launch.instances: not in this version");
        }
        let library = self.roms.as_ref().and_then(|roms| roms.source);
        faults.check(library.is_none(), "roms.source: not in this version");
        let firmware = self.bios.as_ref().and_then(|bios| bios.firmware.as_ref()).and_then(|it| it.kind);
        faults.check(firmware.is_none(), "bios.firmware.kind: not in this version");
    }

    fn check_game_settings(&self, faults: &mut Faults) {
        if let Some(ProfileSaves::Shared(saves)) = &self.profile_saves {
            faults.check(
                !saves.supported && !saves.why.is_empty(),
                "profileSaves: supported is false, with why",
            );
        }
        let Some(settings) = &self.per_game else { return };
        if settings.supported {
            let is_whole = settings.path.is_some()
                && settings.format.is_some()
                && settings.key.is_some()
                && settings.merge.is_some();
            faults.check(is_whole, "perGame: needs path, format, key and merge");
        } else {
            let is_reason = settings.why.as_ref().is_some_and(|why| !why.is_empty());
            faults.check(is_reason, "perGame: not supported needs why");
            let is_bare = settings.path.is_none() && settings.key.is_none() && settings.profiles.is_empty();
            faults.check(is_bare, "perGame: not supported goes without path, key and profiles");
        }
    }
}

struct Faults(Vec<String>);

impl Faults {
    fn check(&mut self, is_right: bool, fault: &str) {
        if !is_right {
            self.0.push(fault.to_owned());
        }
    }

    fn pattern(&mut self, field: &str, pattern: Option<&str>) {
        if let Some(Err(error)) = pattern.map(Regex::new) {
            self.0.push(format!("{field}: not a regular expression: {error}"));
        }
    }
}

fn check_roms(roms: &Roms, faults: &mut Faults) {
    let is_folder = |dir: &String| {
        dir.strip_prefix("emu/").is_some_and(|name| {
            !name.is_empty()
                && name.bytes().all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'))
        })
    };
    faults.check(roms.dir.as_ref().is_none_or(is_folder), "roms.dir: not emu/<name>");
    let is_suffix = |pattern: &String| {
        pattern.strip_prefix("*.").is_some_and(|suffix| {
            !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_alphanumeric())
        })
    };
    let of_consoles = roms.consoles.iter().flat_map(|console| &console.extensions);
    faults.check(roms.extensions.iter().chain(of_consoles).all(is_suffix), "roms.extensions: not *.ext");
    faults.check(roms.consoles.len() != 1, "roms.consoles: two at least");
    for console in &roms.consoles {
        let is_id = console.id.len() <= 32
            && !console.id.starts_with('-')
            && !console.id.is_empty()
            && console.id.bytes().all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-'));
        faults.check(is_id, "roms.consoles.id: not a name");
        faults.check(!console.extensions.is_empty(), "roms.consoles.extensions: empty");
        let is_number = |text: &str| text.parse::<u32>().is_ok_and(|number| number > 0);
        let is_ratio = console.ratio.as_ref().is_none_or(|ratio| {
            ratio.split_once(':').is_some_and(|(width, height)| is_number(width) && is_number(height))
        });
        faults.check(is_ratio, "roms.consoles.ratio: not W:H");
    }
}

fn is_color(text: &str) -> bool {
    text.strip_prefix('#')
        .is_some_and(|digits| digits.len() == 6 && digits.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

/// Relative, and never above its folder, by the rules of both systems.
fn is_inside(name: &str) -> bool {
    !name.is_empty()
        && !name.contains(['\\', ':'])
        && !name.split('/').any(|part| matches!(part, "" | "." | ".."))
}

/// A folder, or a file, that belongs to one emulator.
fn is_place(text: &str, system: Os) -> bool {
    let after = |start: &str| text.strip_prefix(start).filter(|rest| is_inside(rest));
    // A folder of its own beside those of the player, in plain sight.
    let is_own = after("@HOME@/").is_some_and(|rest| {
        let first = rest.split('/').next().unwrap_or_default().to_lowercase();
        !first.starts_with('.') && !(system == Os::Windows && LOADED_BY_WINDOWS.contains(&first.as_str()))
    });
    let starts = match system {
        Os::Windows => ["@EMULATORS@/", "@GAMECORE_DATA@/emulators/"].as_slice(),
        Os::Linux => &["@FLATPAK_CONFIG@/", "@FLATPAK_DATA@/", "@FLATPAK_CACHE@/"],
    };
    let is_in_settings = || {
        SETTINGS_OF_HOME.iter().filter_map(|start| after(start)).any(|rest| {
            let first = rest.split('/').next().unwrap_or_default();
            !RUN_BY_THE_SESSION.contains(&first)
        })
    };
    is_own || starts.iter().any(|start| after(start).is_some()) || (system == Os::Linux && is_in_settings())
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn faults(change: impl FnOnce(&mut Value), system: Os) -> Vec<String> {
        let mut json = json!({"id": "x", "kind": "emulator", "label": "X", "platform": "X", "color": "#00439c",
            "windows": true, "roms": {"dir": "emu/x", "extensions": ["*.iso"]}, "launch": {"path": "x"},
            "perGame": {"supported": false, "why": "Nobody tried."}});
        change(&mut json);
        Pack::read(json, system).unwrap().unwrap().faults(system)
    }

    #[test]
    fn a_plain_pack_has_no_fault() {
        assert_eq!(faults(|_| {}, Os::Linux), Vec::<String>::new());
        assert_eq!(faults(|_| {}, Os::Windows), Vec::<String>::new());
    }

    #[test]
    fn a_folder_the_player_keeps_may_end_with_a_slash() {
        let install = json!({"provider": "github", "repo": "a/b", "asset": "x", "version": "latest",
            "dir": "x", "entry": "x.exe", "portable": "user/", "keep": ["user/", "a.ini"]});
        assert_eq!(faults(|pack| pack["install"] = install, Os::Windows), Vec::<String>::new());
    }

    #[test]
    fn each_rule_of_the_fields_is_held() {
        let cases: Vec<(&str, Value, &str)> = vec![
            ("color", json!("red"), "color"),
            ("label", json!(""), "label"),
            ("roms", Value::Null, "roms: missing"),
            ("perGame", Value::Null, "perGame: missing"),
            ("perGame", json!({"supported": false}), "needs why"),
            ("perGame", json!({"supported": true}), "needs path"),
            ("kind", json!("app"), "not for an application"),
            ("portsOnly", json!(true), "goes without"),
            ("launch", Value::Null, "launch: missing"),
            ("launch", json!({}), "launch.path: missing"),
            ("launch", json!({"path": "x", "core": "y"}), "only with kind retroarch"),
            ("launch", json!({"kind": "retroarch", "core": "y"}), "needs core, config"),
            ("launch", json!({"path": "x", "ready": {}}), "exactly one"),
            ("launch", json!({"path": "x", "ready": {"title": "("}}), "not a regular expression"),
            ("launch", json!({"path": "x", "ready": {"title": "a", "timeoutSec": 1}}), "5 to 600"),
            ("launch", json!({"path": "x", "fullscreen": {"wmClass": []}}), "wmClass: empty"),
            ("roms", json!({"dir": "emu/../config"}), "roms.dir"),
            ("roms", json!({"extensions": ["iso"]}), "roms.extensions"),
            ("roms", json!({"consoles": [{"id": "a", "label": "A", "extensions": ["*.a"]}]}), "two at least"),
            ("controllers", json!({"maxPlayers": 5, "strategy": "none"}), "0 to 4"),
            (
                "controllers",
                json!({"maxPlayers": 1, "strategy": "none", "target": "../x"}),
                "outside config.dest",
            ),
            ("controllers", json!({"maxPlayers": 1, "strategy": "dolphin"}), "not in this version"),
            (
                "launch",
                json!({"path": "x", "requires": [{"check": "firmware", "message": "x"}]}),
                "not in this version",
            ),
            ("launch", json!({"path": "x", "session": "steam"}), "not in this version"),
            ("roms", json!({"source": "lutris"}), "not in this version"),
            ("usb", json!([{"vidPid": "054C:0268", "class": "adapter", "note": "x"}]), "usb.vidPid"),
            ("install", json!({"provider": "flatpak", "appIds": ["--user"]}), "install.appIds"),
            (
                "install",
                json!({"provider": "github", "repo": "a/b", "asset": "x", "version": "latest",
                "dir": "../..", "entry": "x.exe"}),
                "install.dir",
            ),
            (
                "install",
                json!({"provider": "github", "repo": "a/b", "asset": "x", "version": "latest",
                "dir": "x", "entry": "x.exe", "portable": "../user/"}),
                "outside install.dir",
            ),
            ("profileSaves", json!({"supported": true, "why": "x"}), "profileSaves"),
        ];
        for (field, value, expected) in cases {
            let found = faults(|pack| pack[field] = value.clone(), Os::Linux);
            assert!(found.iter().any(|fault| fault.contains(expected)), "{field} {value}: {found:?}");
        }
    }

    // spec 07 section 8: any absolute path was accepted.
    #[test]
    fn a_pack_writes_in_the_folders_of_an_emulator_only() {
        let is_refused =
            |dest: &str, system| !faults(|pack| pack["config"] = json!({"dest": dest}), system).is_empty();
        for dest in
            ["@FLATPAK_CONFIG@/ppsspp/PSP/SYSTEM", "@HOME@/.config/mgba", "@HOME@/.local/share/duckstation"]
        {
            assert!(!is_refused(dest, Os::Linux), "{dest}");
            assert!(is_refused(dest, Os::Windows), "{dest}");
        }
        assert!(!is_refused("@EMULATORS@/retroarch/gamecore", Os::Windows));
        assert!(!is_refused("@HOME@/demostation/bios", Os::Linux));
        assert!(!is_refused("@HOME@/demostation/bios", Os::Windows));
        assert!(is_refused("@HOME@/AppData/Roaming/x", Os::Windows));
        for dest in [
            "/etc",
            "/home/x/.config/y",
            "@HOME@",
            "@HOME@/.ssh",
            "@HOME@/.config",
            "@HOME@/.config/../.ssh",
            "@HOME@/.config/autostart",
            "@HOME@/.config/./autostart",
            "@HOME@/.config//autostart",
            "@HOME@/.config/systemd/user",
            "@GAMECORE_DATA@/config",
            "@GAMECORE_PATH@/x",
            "@EMULATORS@/..",
            "C:/Windows",
            r"@EMULATORS@\..\x",
            "",
        ] {
            assert!(is_refused(dest, Os::Linux) && is_refused(dest, Os::Windows), "{dest}");
        }
    }
}
