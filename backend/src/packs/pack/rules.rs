//! What the types of a pack cannot say. A pack that breaks one of these is not loaded.

use platform::Os;
use regex::Regex;

use super::{
    Install, Instances, LaunchKind, Pack, PackKind, PadBehaviour, ProfileSaves, Roms,
    places::{beside, is_inside, is_place},
};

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
            let bases: Vec<&String> = self
                .config
                .iter()
                .flat_map(|it| [Some(&it.dest), it.native_dest.as_ref()])
                .flatten()
                .collect();
            let is_right = |config: &Option<String>, path: &Option<String>| match (config, path) {
                (Some(config), _) => {
                    let is_there = |base: &&String| beside(base, config).is_some_and(|it| place(&it));
                    !bases.is_empty() && bases.iter().all(is_there)
                }
                (None, Some(path)) => place(path),
                (None, None) => false,
            };
            faults.check(
                saves.keys.iter().all(|key| is_right(&key.config, &key.path))
                    && saves.dirs.iter().all(|dir| is_right(&dir.config, &dir.path)),
                "profileSaves: a path that is not one of an emulator",
            );
            // Joined to the folder of a profile.
            let of_values = saves.keys.iter().filter_map(|key| key.value.as_ref()?.strip_prefix("@SAVES@"));
            let is_in_profile = saves.dirs.iter().filter_map(|dir| dir.name.as_deref()).all(is_inside)
                && of_values
                    .map(|rest| rest.trim_matches('/'))
                    .all(|rest| rest.is_empty() || is_inside(rest))
                && saves
                    .empty_save
                    .as_ref()
                    .is_none_or(|suffix| is_inside(&format!("x{suffix}")) && !suffix.contains('/'));
            faults.check(is_in_profile, "profileSaves: a name outside the folder of a profile");
        }
        let asset = self.overlay.as_ref().and_then(|overlay| overlay.asset.as_deref());
        faults.check(asset.is_none_or(is_inside), "overlay.asset: not relative");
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
            Some(Install::Retroarch { core }) => {
                let is_name = !core.is_empty()
                    && core.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'));
                faults.check(is_name, "install.core: not the name of a core");
            }
            Some(Install::Stremio {}) | None => {}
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
        faults.check(pads.multitap.is_none(), "controllers.multitap: not in this version");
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

    // spec 04 R29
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
                "controllers",
                json!({"maxPlayers": 4, "strategy": "none", "multitap": {"section": "Pad", "key": "Multitap",
                    "value": "1", "offValue": "0", "fromPlayer": 3}}),
                "multitap: not in this version",
            ),
            ("perGame", json!({"supported": true, "path": "@HOME@/x/all.ini"}), "@GAMEID@"),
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
            ("install", json!({"provider": "retroarch", "core": "../../x"}), "install.core"),
            ("overlay", json!({"asset": "../../../x.png"}), "overlay.asset"),
            ("profileSaves", json!({"supported": true, "why": "x"}), "profileSaves"),
        ];
        for (field, value, expected) in cases {
            let found = faults(|pack| pack[field] = value.clone(), Os::Linux);
            assert!(found.iter().any(|fault| fault.contains(expected)), "{field} {value}: {found:?}");
        }
    }

    #[test]
    fn a_save_is_in_a_folder_of_the_emulator_and_of_the_profile() {
        let found = |saves: Value, system| {
            faults(
                |pack| {
                    pack["config"] = json!({"dest": "@HOME@/.config/x/PSP/SYSTEM"});
                    pack["profileSaves"] = saves;
                },
                system,
            )
        };
        let key = |more: Value| {
            let mut key = json!({"key": "a", "value": "@SAVES@/a"});
            key.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            json!({"keys": [key]})
        };
        for right in [
            json!({"dirs": [{"config": "../SAVEDATA"}, {"config": "s", "as": "save/a"}], "emptySave": ".sav"}),
            json!({"dirs": [{"path": "@FLATPAK_DATA@/x/save"}]}),
            key(json!({"config": "x.ini"})),
            key(json!({"config": "x.ini", "value": "@SAVES@"})),
        ] {
            assert_eq!(found(right.clone(), Os::Linux), Vec::<String>::new(), "{right}");
        }
        for wrong in [
            json!({"dirs": [{"config": "../../../../.ssh"}]}),
            json!({"dirs": [{"config": "../../../autostart"}]}),
            json!({"dirs": [{"config": "../../../../../../etc"}]}),
            json!({"dirs": [{"config": "../../../../../@HOME@/x"}]}),
            json!({"dirs": [{"config": "/etc"}]}),
            json!({"dirs": [{"path": "@HOME@/.ssh"}]}),
            json!({"dirs": [{}]}),
            json!({"dirs": [{"config": "s", "as": "../../other"}]}),
            json!({"dirs": [{"config": "s", "as": "/etc"}]}),
            json!({"dirs": [], "emptySave": "/../../x"}),
            key(json!({"config": "../../../../.profile"})),
            key(json!({"config": "x.ini", "value": "@SAVES@/../../x"})),
        ] {
            assert!(!found(wrong.clone(), Os::Linux).is_empty(), "{wrong}");
        }
        let without_settings =
            faults(|pack| pack["profileSaves"] = json!({"dirs": [{"config": "s"}]}), Os::Linux);
        assert!(!without_settings.is_empty());
    }
}
