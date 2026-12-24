//! Reading the packs of this PC: those of the release, of the signed channel, then of the owner, each
//! replacing the whole pack of the one before. Spec 07 §1.1, §1.2.

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant, SystemTime},
};

use platform::{Os, files};
use serde_json::Value;

use super::{Pack, PackOrigin};
use crate::foundation::{PackId, paths::Paths};

const PACK_FILE: &str = "pack.json";
/// Fields that run code, or write where only the installer may. Only for a pack that came with the release:
/// this is the one list, for the owner's folder and for the signed channel.
const PRIVILEGED: [&str; 8] =
    ["files", "hostAccess", "packages", "postInstall", "sandbox", "secrets", "services", "sources"];
/// Pictures by order of preference, when one name has several.
const PICTURES: [&str; 5] = ["webp", "png", "jpg", "jpeg", "svg"];

/// One pack that can be used.
#[derive(Debug, Clone)]
pub(super) struct Found {
    pub pack: Arc<Pack>,
    pub origin: PackOrigin,
    pub folder: PathBuf,
    /// What it asked for and did not get.
    pub restricted: Vec<String>,
}

impl Found {
    pub fn logo(&self) -> Option<PathBuf> {
        ["logo.png", "logo.svg"].iter().map(|name| self.folder.join(name)).find(|path| path.is_file())
    }
}

pub(super) type Catalogue = BTreeMap<PackId, Found>;

/// Where each file was, and its date and size.
type Stamps = Vec<(PackOrigin, PathBuf, Option<(SystemTime, u64)>)>;

/// An antivirus holds a new file for an instant. One nobody may read must not cost every request.
const LOOK_AGAIN: Duration = Duration::from_secs(3);

/// The packs as last read. They are read again when one of their files is another.
#[derive(Default)]
pub(super) struct Loader(Mutex<Option<Last>>);

struct Last {
    stamps: Stamps,
    packs: Arc<Catalogue>,
    /// One could not be read: until then, this is the catalogue.
    until: Option<Instant>,
}

impl Loader {
    /// Blocks.
    pub fn packs(&self, paths: &Paths, system: Os) -> Arc<Catalogue> {
        let stamps = stamps(paths);
        let mut last = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let is_good =
            |last: &&Last| last.stamps == stamps && last.until.is_none_or(|end| Instant::now() < end);
        if let Some(last) = last.as_ref().filter(is_good) {
            return last.packs.clone();
        }
        let mut packs = Catalogue::new();
        let mut until = None;
        for (origin, folder, _) in &stamps {
            match read_pack(folder, *origin, system) {
                Ok(Some(found)) => {
                    packs.insert(found.pack.id.clone(), found);
                }
                Ok(None) => {}
                Err(Fault::Held(error)) => {
                    log::warn!("{}: cannot be read now: {error}", folder.display());
                    until = Some(Instant::now() + LOOK_AGAIN);
                }
                Err(Fault::Wrong(reason)) => log::warn!("{}: left out: {reason}", folder.display()),
            }
        }
        let packs = Arc::new(packs);
        *last = Some(Last { stamps, packs: packs.clone(), until });
        packs
    }
}

/// The folders that call themselves packs, in the order they replace each other.
fn stamps(paths: &Paths) -> Stamps {
    let mut found = Vec::new();
    for (origin, folder) in tiers(paths) {
        let entries = match fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(error) => {
                if error.kind() != io::ErrorKind::NotFound {
                    log::warn!("{}: {error}", folder.display());
                }
                continue;
            }
        };
        let mut folders: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
        folders.sort();
        for folder in folders {
            let is_hidden =
                folder.file_name().is_none_or(|name| name.to_string_lossy().starts_with(['.', '_']));
            if is_hidden || !folder.is_dir() {
                continue;
            }
            let stamp =
                fs::metadata(folder.join(PACK_FILE)).and_then(|file| Ok((file.modified()?, file.len())));
            found.push((origin, folder, stamp.ok()));
        }
    }
    found
}

fn tiers(paths: &Paths) -> [(PackOrigin, PathBuf); 3] {
    [
        (PackOrigin::Shipped, paths.shipped_packs()),
        (PackOrigin::Remote, paths.remote_packs()),
        (PackOrigin::Local, paths.local_packs()),
    ]
}

#[derive(Debug)]
pub(super) enum Fault {
    /// Perhaps good: worth another look.
    Held(io::Error),
    Wrong(String),
}

/// The pack of a folder. `Ok(None)`: it is not for this system.
pub(super) fn read_pack(folder: &Path, origin: PackOrigin, system: Os) -> Result<Option<Found>, Fault> {
    let name = folder.file_name().unwrap_or_default().to_string_lossy();
    let id =
        PackId::parse(&name).ok_or_else(|| Fault::Wrong("the folder's name is not a pack's".to_owned()))?;
    let bytes = files::read_shared(&folder.join(PACK_FILE)).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => Fault::Wrong(format!("no {PACK_FILE}")),
        _ => Fault::Held(error),
    })?;
    // Notepad writes this mark in front of UTF-8.
    let text = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    let mut json: Value = serde_json::from_slice(text).map_err(|error| Fault::Wrong(error.to_string()))?;
    let mut restricted = Vec::new();
    if origin != PackOrigin::Shipped {
        restricted = drop_privileged(&mut json);
        if folder.join("generator.py").exists() {
            restricted.push("generator.py".to_owned());
        }
    }
    let Some(pack) = Pack::read(json, system).map_err(Fault::Wrong)? else { return Ok(None) };
    if pack.id != id {
        return Err(Fault::Wrong(format!("it calls itself {}", pack.id)));
    }
    let faults = pack.faults(system);
    if !faults.is_empty() {
        return Err(Fault::Wrong(faults.join("; ")));
    }
    Ok(Some(Found { pack: Arc::new(pack), origin, folder: folder.to_owned(), restricted }))
}

/// Takes the privileged fields out, those of the `linux` and `windows` blocks too. Gives their names.
pub(super) fn drop_privileged(json: &mut Value) -> Vec<String> {
    let mut dropped = Vec::new();
    let Some(fields) = json.as_object_mut() else { return dropped };
    for name in PRIVILEGED {
        if fields.shift_remove(name).is_some() {
            dropped.push(name.to_owned());
        }
    }
    for device in fields.get_mut("usb").and_then(Value::as_array_mut).into_iter().flatten() {
        if device.as_object_mut().is_some_and(|device| device.shift_remove("udevRule").is_some()) {
            dropped.push("usb.udevRule".to_owned());
        }
    }
    for system in ["linux", "windows"] {
        dropped.extend(fields.get_mut(system).map(drop_privileged).unwrap_or_default());
    }
    dropped.sort();
    dropped.dedup();
    dropped
}

/// The pictures a theme may choose from, by name: those of each folder of the pack, then the owner's own.
pub(super) fn pictures(paths: &Paths, id: &PackId) -> BTreeMap<String, PathBuf> {
    let mut merged = BTreeMap::new();
    for (_, folder) in tiers(paths) {
        merged.extend(pictures_in(&folder.join(id.as_str()).join("art")));
    }
    merged.extend(pictures_in(&paths.art().join(id.as_str())));
    merged
}

fn pictures_in(folder: &Path) -> BTreeMap<String, PathBuf> {
    let mut found: BTreeMap<String, (usize, PathBuf)> = BTreeMap::new();
    for path in fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()) {
        let text = |part: Option<&std::ffi::OsStr>| part.unwrap_or_default().to_string_lossy().to_lowercase();
        let (name, suffix) = (text(path.file_stem()), text(path.extension()));
        let Some(rank) = PICTURES.iter().position(|known| *known == suffix) else { continue };
        // It travels in URLs, and themes read it as a key.
        let is_plain = name.len() <= 32
            && !name.starts_with('-')
            && !name.is_empty()
            && name.bytes().all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-'));
        let is_better = found.get(&name).is_none_or(|(known, other)| (rank, &path) < (*known, other));
        if is_plain && is_better && path.is_file() {
            found.insert(name, (rank, path));
        }
    }
    found.into_iter().map(|(name, (_, path))| (name, path)).collect()
}

#[cfg(test)]
mod tests {
    use platform::roots::Roots;
    use serde_json::json;
    use tempfile::TempDir;

    use super::*;

    struct Box {
        _folder: TempDir,
        paths: Paths,
        loader: Loader,
    }

    impl Box {
        fn new() -> Self {
            let folder = tempfile::tempdir().unwrap();
            let place = |name: &str| folder.path().join(name);
            let paths = Paths::new(Roots {
                root: place("program"),
                data: place("data"),
                state: place("state"),
                home: place("home"),
            });
            Self { _folder: folder, paths, loader: Loader::default() }
        }

        fn write(&self, tier: PathBuf, name: &str, json: &Value) -> PathBuf {
            let folder = tier.join(name);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join(PACK_FILE), json.to_string()).unwrap();
            folder
        }

        fn packs(&self) -> Arc<Catalogue> {
            self.loader.packs(&self.paths, Os::Linux)
        }

        fn get(&self, id: &str) -> Option<Found> {
            self.packs().get(&PackId::parse(id).unwrap()).cloned()
        }
    }

    fn pack(id: &str) -> Value {
        json!({"id": id, "kind": "emulator", "label": id, "platform": "X", "color": "#00439c", "roms": {},
            "launch": {"path": "x"}, "perGame": {"supported": false, "why": "Nobody tried."}})
    }

    // spec 07 R1, R2
    #[test]
    fn a_bad_pack_is_left_out_and_the_others_load() {
        let pc = Box::new();
        pc.write(pc.paths.shipped_packs(), "nes", &pack("nes"));
        pc.write(pc.paths.shipped_packs(), "other", &pack("nes"));
        pc.write(pc.paths.shipped_packs(), "_schema", &pack("schema"));
        pc.write(pc.paths.shipped_packs(), ".git", &pack("git"));
        pc.write(pc.paths.shipped_packs(), "Upper", &pack("upper"));
        let broken = pc.write(pc.paths.shipped_packs(), "broken", &pack("broken"));
        fs::write(broken.join(PACK_FILE), "{").unwrap();
        let mut unknown = pack("unknown");
        unknown["colour"] = json!("x");
        pc.write(pc.paths.shipped_packs(), "unknown", &unknown);
        fs::create_dir(pc.paths.shipped_packs().join("empty")).unwrap();
        fs::write(pc.paths.shipped_packs().join("CATALOG_VERSION"), "1").unwrap();
        assert_eq!(pc.packs().keys().map(PackId::as_str).collect::<Vec<_>>(), ["nes"]);
    }

    // spec 07 R3
    #[test]
    fn a_later_pack_replaces_the_whole_one_before() {
        let pc = Box::new();
        let mut shipped = pack("nes");
        shipped["description"] = json!("shipped");
        pc.write(pc.paths.shipped_packs(), "nes", &shipped);
        pc.write(pc.paths.remote_packs(), "nes", &pack("nes"));
        let found = pc.get("nes").unwrap();
        assert_eq!((found.origin, found.pack.description.as_str()), (PackOrigin::Remote, ""));
        pc.write(pc.paths.local_packs(), "nes", &pack("nes"));
        assert_eq!(pc.get("nes").unwrap().origin, PackOrigin::Local);
    }

    // spec 07 R4, R5, R9; section 8: `files`, `secrets` and `udevRule` passed.
    #[test]
    fn only_a_pack_of_the_release_has_privileged_fields() {
        let pc = Box::new();
        let mut greedy = pack("nes");
        greedy["usb"] =
            json!([{"vidPid": "054c:0268", "class": "adapter", "note": "x", "udevRule": "MODE=0666"}]);
        greedy["postInstall"] = json!([{"run": "steps/x.py"}]);
        greedy["windows"] = json!({"secrets": [{"key": "A", "label": "A"}]});
        greedy["linux"] = json!({
            "files": [{"src": "x", "dest": "/etc/x"}],
            "hostAccess": {"uinput": true},
            "packages": {"pacman": ["x"]},
            "sandbox": {"filesystem": ["host"]},
            "secrets": [{"key": "A", "label": "A"}],
            "services": [{"unit": "x.service"}],
            "sources": [{"git": "x", "dest": "/opt/x"}],
        });
        let all: Vec<&str> = PRIVILEGED.into_iter().chain(["usb.udevRule"]).collect();
        for (tier, origin) in [
            (pc.paths.shipped_packs(), PackOrigin::Shipped),
            (pc.paths.remote_packs(), PackOrigin::Remote),
            (pc.paths.local_packs(), PackOrigin::Local),
        ] {
            pc.write(tier, "nes", &greedy);
            let found = pc.get("nes").unwrap();
            assert_eq!(found.origin, origin);
            let pack = &found.pack;
            let kept = [
                !pack.files.is_empty(),
                pack.host_access.is_some(),
                pack.packages.is_some(),
                !pack.post_install.is_empty(),
                pack.sandbox.is_some(),
                !pack.secrets.is_empty(),
                !pack.services.is_empty(),
                !pack.sources.is_empty(),
                pack.usb.iter().any(|device| device.udev_rule.is_some()),
            ];
            let is_shipped = origin == PackOrigin::Shipped;
            assert_eq!(kept, [is_shipped; 9]);
            assert_eq!(found.restricted, if is_shipped { Vec::new() } else { all.clone() });
        }
        let folder = pc.write(pc.paths.local_packs(), "coded", &pack("coded"));
        fs::write(folder.join("generator.py"), "").unwrap();
        assert_eq!(pc.get("coded").unwrap().restricted, ["generator.py"]);
    }

    // spec 07 R6
    #[test]
    fn a_pack_is_read_again_only_when_it_changed_or_could_not_be_read() {
        let pc = Box::new();
        let folder = pc.write(pc.paths.shipped_packs(), "nes", &pack("nes"));
        assert!(Arc::ptr_eq(&pc.packs(), &pc.packs()));
        let mut longer = pack("nes");
        longer["description"] = json!("longer");
        pc.write(pc.paths.shipped_packs(), "nes", &longer);
        assert_eq!(pc.get("nes").unwrap().pack.description, "longer");

        // A folder in the place of the file: it is there, and cannot be read.
        fs::remove_file(folder.join(PACK_FILE)).unwrap();
        fs::create_dir(folder.join(PACK_FILE)).unwrap();
        assert!(pc.get("nes").is_none());
        assert!(Arc::ptr_eq(&pc.packs(), &pc.packs()), "kept for a moment");
        let before = pc.packs();
        pc.loader.0.lock().unwrap().as_mut().unwrap().until = Some(Instant::now());
        assert!(!Arc::ptr_eq(&before, &pc.packs()), "then looked at again");
    }

    // spec 07 R55
    #[test]
    fn a_picture_of_a_replaced_pack_stays_and_the_owner_s_wins() {
        let pc = Box::new();
        let id = PackId::parse("nes").unwrap();
        let write = |folder: PathBuf, name: &str| {
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join(name), "").unwrap();
            folder.join(name)
        };
        let shipped = pc.paths.shipped_packs().join("nes/art");
        let console = write(shipped.clone(), "console.webp");
        write(shipped.clone(), "console.png");
        write(shipped.clone(), "a b.png");
        write(shipped.clone(), "SOURCE.md");
        let pad = write(shipped, "Pad.JPG");
        pc.write(pc.paths.local_packs(), "nes", &pack("nes"));
        let found = pictures(&pc.paths, &id);
        assert_eq!(found, BTreeMap::from([("console".to_owned(), console), ("pad".to_owned(), pad)]));

        let own = write(pc.paths.art().join("nes"), "console.svg");
        assert_eq!(pictures(&pc.paths, &id).get("console"), Some(&own));
    }
}
