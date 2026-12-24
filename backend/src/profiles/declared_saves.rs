//! What a pack, or the header of a port, says of its saves. Spec 04 §1.5.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use platform::files;
use sha1::{Digest, Sha1};

use super::{
    pack_paths::{config_folder, expand, plain},
    save_options::SaveOption,
};
use crate::{
    App,
    foundation::{PackId, SystemId, errors::Result, text},
    packs::{self, LaunchPlan, Pack, PackKind, PlacedSaves, PlanKind, PortScript, ProfileSaves, SaveKey},
};

/// The folder of who plays, in the options of a pack.
const TOKEN: &str = "@SAVES@";
/// Native ports, in the folder a profile has for their console.
const PORTS: &str = "ports";

#[derive(Debug)]
pub struct Declared {
    /// Two games with the same key write the same files of an emulator.
    pub key: String,
    /// In the folder of a profile.
    pub folder: PathBuf,
    pub options: Vec<DeclaredOption>,
    pub folders: Vec<DeclaredFolder>,
    /// Suffix of the empty save of a game the profile never played.
    pub empty_save: Option<String>,
    /// The folder a port is told to use.
    pub port_folder: Option<PathBuf>,
}

#[derive(Debug)]
pub struct DeclaredOption {
    pub option: SaveOption,
    /// With the token. `None`: only its default matters.
    value: Option<String>,
    is_quoted: bool,
}

#[derive(Debug)]
pub struct DeclaredFolder {
    pub path: PathBuf,
    /// In the folder of the profile.
    pub name: String,
    /// One of two layouts the emulator has used.
    pub is_optional: bool,
}

/// `None`: one save for everybody.
pub fn declared(app: &App, plan: &LaunchPlan) -> Result<Option<Declared>> {
    if let Some(port) = &plan.port {
        return Ok(Some(of_port(&plan.game.system_id, port)));
    }
    let Some(pack) = plan.pack.as_ref().filter(|_| plan.kind != PlanKind::App) else { return Ok(None) };
    let owner = match &pack.shares_emulator {
        Some(owner) => packs::pack(app, owner),
        None => Some(pack.clone()),
    };
    match owner {
        Some(owner) => of_pack(app, &owner, &plan.program),
        None => Ok(None),
    }
}

pub fn of_pack(app: &App, pack: &Pack, program: &Path) -> Result<Option<Declared>> {
    let saves = match &pack.profile_saves {
        None | Some(ProfileSaves::Shared(_)) => return Ok(None),
        // Pads carry no profile: the other windows of melonDS keep its own places.
        Some(ProfileSaves::Named(_)) => &melonds_saves(),
        Some(ProfileSaves::Placed(saves)) => saves,
    };
    let PlacedSaves { keys, dirs, empty_save } = saves;
    let find = |config: &Option<String>, path: &Option<String>| match (config, path) {
        (Some(config), _) => Ok(plain(&config_folder(app, pack, program)?.join(config))),
        (None, Some(path)) => expand(app, pack, path),
        (None, None) => Err(anyhow::anyhow!("{}: a save without a place", pack.id).into()),
    };
    let quote = |text: String, is_quoted: bool| if is_quoted { format!("\"{text}\"") } else { text };

    let options = keys.iter().map(|key| {
        let default = key.default.as_ref().map(|default| {
            let expanded = app.machine.programs.expand(default, &super::pack_paths::places(app, pack));
            quote(expanded, key.quote)
        });
        let file = find(&key.config, &key.path)?;
        let option = SaveOption { file, section: key.section.clone(), key: key.key.clone(), default };
        Ok(DeclaredOption { option, value: key.value.clone(), is_quoted: key.quote })
    });
    let folders = dirs.iter().map(|dir| {
        let path = find(&dir.config, &dir.path)?;
        let name = dir.name.clone().unwrap_or_else(|| name_of(&path));
        Ok(DeclaredFolder { path, name, is_optional: dir.optional })
    });
    Ok(Some(Declared {
        key: pack.id.to_string(),
        folder: pack.id.as_str().into(),
        options: options.collect::<Result<_>>()?,
        folders: folders.collect::<Result<_>>()?,
        empty_save: empty_save.clone(),
        port_folder: None,
    }))
}

/// The only pack that names its saves this way. Both options are for its first window.
fn melonds_saves() -> PlacedSaves {
    let key = |key: &str| SaveKey {
        config: Some("melonDS.toml".to_owned()),
        path: None,
        section: Some("Instance0".to_owned()),
        key: key.to_owned(),
        value: Some(TOKEN.to_owned()),
        default: None,
        quote: true,
    };
    PlacedSaves { keys: ["SaveFilePath", "SavestatePath"].map(key).to_vec(), ..PlacedSaves::default() }
}

/// By the plan, which holds the header as it was allowed: the file may have changed since.
fn of_port(system: &SystemId, port: &PortScript) -> Declared {
    let system = system.as_str().to_lowercase();
    let folder = |path: &PathBuf| DeclaredFolder {
        path: path.clone(),
        name: port_folder_name(path),
        is_optional: false,
    };
    let script = name_of(&port.path);
    Declared {
        // One for every port of the console: two may share a folder of saves.
        key: format!("{system}:{PORTS}"),
        folder: Path::new(&system).join(PORTS),
        options: Vec::new(),
        folders: port.saves.iter().map(folder).collect(),
        empty_save: None,
        port_folder: Some(text::stem(&script).into()),
    }
}

/// Readable, and two ports whose folders are both called `saves` get one each. On the players' disks: the
/// spelling never changes.
fn port_folder_name(path: &Path) -> String {
    let digest = Sha1::digest(files::path_identity(path).as_bytes());
    let digits: String = digest.iter().take(4).map(|byte| format!("{byte:02x}")).collect();
    format!("{}-{digits}", name_of(path))
}

fn name_of(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

impl DeclaredOption {
    /// The text to write for a profile whose folder is `folder`. The folder the option names is made first:
    /// RetroArch ignores one that is not there, and plays on the first profile's saves.
    pub fn value_in(&self, folder: &Path) -> Result<Option<String>> {
        let Some(value) = &self.value else { return Ok(None) };
        if let Some(inside) = value.strip_prefix(TOKEN) {
            let inside = inside.trim_matches('/');
            let named = folder.join(inside);
            // A memory card is a file the emulator makes itself: a folder of that name would stop it.
            let is_file = !text::suffix(text::base_name(inside)).is_empty();
            let wanted = if is_file { named.parent().unwrap_or(folder) } else { &named };
            fs::create_dir_all(wanted)?;
        }
        let text = value.replace(TOKEN, &files::path_for_emulator(folder));
        Ok(Some(if self.is_quoted { format!("\"{text}\"") } else { text }))
    }
}

fn is_separate(saves: Option<&ProfileSaves>) -> bool {
    matches!(saves, Some(ProfileSaves::Named(_) | ProfileSaves::Placed(_)))
}

/// Whether the saves of this system follow the profile. Blocks.
pub fn has_separate_saves(app: &App, system: &SystemId) -> bool {
    let owner = PackId::parse(&system.as_str().to_lowercase()).and_then(|pack| packs::owner(app, &pack));
    owner.is_some_and(|owner| is_separate(owner.profile_saves.as_ref()))
}

/// The systems whose saves follow the profile, then the emulators whose saves are for everybody.
pub fn labels(app: &App) -> (Vec<String>, Vec<String>) {
    match packs::every_pack(app) {
        Ok(packs) => sort_labels(&packs.into_iter().map(|listed| listed.pack).collect::<Vec<_>>()),
        // The page of the profiles must not fall with the catalogue.
        Err(error) => {
            log::warn!("whose saves are separate is not known: {}", error.words());
            Default::default()
        }
    }
}

fn sort_labels(packs: &[Arc<Pack>]) -> (Vec<String>, Vec<String>) {
    let by_id: HashMap<_, _> = packs.iter().map(|pack| (&pack.id, pack)).collect();
    let (mut separate, mut shared) = (Vec::new(), Vec::new());
    for pack in packs {
        let owner = match &pack.shares_emulator {
            Some(owner) => by_id.get(owner).copied(),
            None => Some(pack),
        };
        if owner.is_some_and(|owner| is_separate(owner.profile_saves.as_ref())) {
            separate.push(pack.label.clone());
        } else if pack.kind == PackKind::Emulator && !pack.ports_only {
            // On a console of ports, the script of each game says where it saves.
            shared.push(pack.label.clone());
        }
    }
    separate.sort();
    shared.sort();
    (separate, shared)
}

#[cfg(test)]
mod tests {
    use platform::Os;
    use serde_json::{Value, json};

    use super::*;
    use crate::server::testing::TestServer;

    fn pack(id: &str, more: Value) -> Arc<Pack> {
        let mut pack = json!({"id": id, "kind": "emulator", "label": id.to_uppercase(), "platform": id,
            "color": "#00439c", "config": {"dest": "@HOME@/emu/config", "nativeDest": "@HOME@/native"}});
        pack.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        Arc::new(Pack::read(pack, Os::Linux).unwrap().unwrap())
    }

    // spec 04 R34
    #[test]
    fn a_shared_emulator_follows_its_owner() {
        let placed = json!({"profileSaves": {"dirs": [{"config": "saves"}]}});
        let packs = [
            pack("gba", placed),
            pack("gbc", json!({"sharesEmulator": "gba"})),
            pack("wine", json!({"profileSaves": {"supported": false, "why": "x"}})),
            pack("lost", json!({"sharesEmulator": "nobody"})),
            pack("ports", json!({"portsOnly": true})),
            pack("video", json!({"kind": "app"})),
        ];
        let (separate, shared) = sort_labels(&packs);
        assert_eq!(separate, ["GBA", "GBC"]);
        assert_eq!(shared, ["LOST", "WINE"]);
    }

    #[test]
    fn the_program_that_starts_says_whose_settings_are_meant() {
        let server = TestServer::start();
        let home = server.folder.path().join("home");
        let pack = pack("gba", json!({"profileSaves": {"dirs": [{"config": "../saves"}]}}));
        let of = |program: &str| {
            let found = of_pack(&server.app, &pack, Path::new(program)).unwrap().unwrap();
            found.folders[0].path.clone()
        };
        assert_eq!(of("/usr/bin/flatpak"), home.join("emu/saves"));
        assert_eq!(of("/usr/bin/mgba-qt"), home.join("saves"));
    }

    #[test]
    fn the_saves_of_melonds_are_two_options_of_its_first_window() {
        let server = TestServer::start();
        let pack = pack("melonds", json!({"profileSaves": "per-instance"}));
        let found = of_pack(&server.app, &pack, Path::new("/usr/bin/flatpak")).unwrap().unwrap();
        let ids: Vec<_> = found.options.iter().map(|wanted| wanted.option.key.as_str()).collect();
        assert_eq!(ids, ["SaveFilePath", "SavestatePath"]);
        assert!(found.options.iter().all(|wanted| wanted.option.file.ends_with("emu/config/melonDS.toml")));
        let folder = server.folder.path().join("robin");
        let written = format!("\"{}\"", files::path_for_emulator(&folder));
        assert_eq!(found.options[0].value_in(&folder).unwrap(), Some(written));
    }

    // spec 04 R41; the digits are those of the present edition
    #[cfg(unix)]
    #[test]
    fn the_folder_of_a_port_keeps_its_name() {
        let path = Path::new("/home/player/Games/Uncharted/saves");
        assert_eq!(port_folder_name(path), "saves-d6193084");
    }

    // spec 04 R36
    #[test]
    fn the_folder_an_option_names_is_made_and_a_file_is_not() {
        let folder = tempfile::tempdir().unwrap();
        let made = |value: &str| {
            let option = SaveOption { file: "/x".into(), section: None, key: "k".into(), default: None };
            let option = DeclaredOption { option, value: Some(value.into()), is_quoted: true };
            option.value_in(folder.path()).unwrap().unwrap()
        };
        let root = files::path_for_emulator(folder.path());
        assert_eq!(made("@SAVES@/sram/"), format!("\"{root}/sram/\""));
        assert!(folder.path().join("sram").is_dir());
        made("@SAVES@/GC/MemoryCardA.raw");
        assert!(folder.path().join("GC").is_dir() && !folder.path().join("GC/MemoryCardA.raw").exists());
        // spec 04 R40
        assert_eq!(made("All VMUs"), "\"All VMUs\"");
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 2);
    }
}
