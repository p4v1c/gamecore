//! The updates and the DLC of `emu/Switch DLC & Updates`, written in `games/<title>/` before Ryujinx starts.
//!
//! It looks there by itself, but while the game starts: too late the first time, and Mario Kart 8 then wrote
//! its save again in the format of version 1.0.0. It also tells what it found in a window no pad can close.
//! The title is in the name of the ticket in each file, `<title><key>.tik`, else in the name of the file
//! itself: nothing is deciphered.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    sync::LazyLock,
};

use regex::Regex;
use serde_json::{Value, json};

use super::{read_json, write_json};
use crate::foundation::{errors::Result, worker::Deadline};

/// Of a title: what is not the game itself.
const PART: u64 = 0xFFF;
const UPDATE: u64 = 0x800;
/// A DLC is numbered from here after its game.
const DLC_STEP: u64 = 0x1000;
/// More is a damaged file.
const MAX_FILES: usize = 0xFFFF;
const MAX_NAMES: usize = 1 << 20;
const ROW: usize = 0x18;

#[expect(clippy::unwrap_used, reason = "a constant that a test runs")]
static TITLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[([0-9A-Fa-f]{16})\]").unwrap());

#[derive(Debug, PartialEq)]
pub enum Extra {
    Update,
    /// Its entry in `dlc_nca_list`.
    Dlc(Value),
}

/// The names of the files in an NSP. Empty: it is none, or it is damaged.
fn names_in(path: &Path) -> Vec<String> {
    let read = || {
        let mut file = File::open(path).ok()?;
        let mut head = [0; 16];
        file.read_exact(&mut head).ok()?;
        let number = |bytes: &[u8]| Some(u32::from_le_bytes(bytes.try_into().ok()?) as usize);
        let (count, size) = (number(head.get(4..8)?)?, number(head.get(8..12)?)?);
        if !head.starts_with(b"PFS0") || count > MAX_FILES || size > MAX_NAMES {
            return None;
        }
        let (mut table, mut names) = (vec![0; count * ROW], vec![0; size]);
        file.read_exact(&mut table).ok()?;
        file.read_exact(&mut names).ok()?;
        let name = |row: &[u8; ROW]| {
            let name = names.get(number(row.get(16..20)?)?..)?.split(|byte| *byte == 0).next()?;
            Some(String::from_utf8_lossy(name).into_owned())
        };
        table.as_chunks().0.iter().map(name).collect::<Option<Vec<_>>>()
    };
    read().unwrap_or_default()
}

/// The title of the game this adds to, and what it is. `None`: a game, or nobody can tell.
pub fn classify(path: &Path) -> Option<(u64, Extra)> {
    let names = names_in(path);
    if names.is_empty() {
        // A cartridge may well have the number of its update in its name.
        return None;
    }
    let title = |text: &str| u64::from_str_radix(text.get(..16)?, 16).ok();
    let tickets = names.iter().filter(|name| name.ends_with(".tik") && name.len() >= 36);
    let mut titles: BTreeSet<u64> = tickets.filter_map(|name| title(name)).collect();
    if titles.is_empty() {
        let name = path.file_name()?.to_string_lossy();
        titles = TITLE.captures_iter(&name).filter_map(|found| title(found.get(1)?.as_str())).collect();
    }
    // A game packed with its update has the ticket of the update alone, but two lists of contents.
    let lists = names.iter().filter(|name| name.ends_with(".cnmt.nca")).count();
    if titles.len() != 1 || lists > 1 {
        return None;
    }
    let title = titles.pop_first()?;
    if title & PART == UPDATE {
        return Some((title & !PART, Extra::Update));
    }
    let mut contents = names.iter().filter(|name| name.ends_with(".nca") && !name.ends_with(".cnmt.nca"));
    match (title & PART, contents.next(), contents.next()) {
        (1.., Some(content), None) => {
            let entry = json!({"path": format!("/{content}"), "title_id": title, "is_enabled": true});
            Some((title.checked_sub(DLC_STEP)? & !PART, Extra::Dlc(entry)))
        }
        _ => None,
    }
}

/// What Ryujinx remembers of one game, and what was found for it.
#[derive(Default)]
struct Title {
    /// `updates.json`.
    updates: Value,
    /// `dlc.json`.
    dlc: Vec<Value>,
    new_updates: Vec<String>,
    new_dlc: Vec<Value>,
}

/// The files Ryujinx finds by itself, and the folders they were looked for in.
struct Extras {
    files: BTreeSet<PathBuf>,
    folders: Vec<PathBuf>,
}

impl Extras {
    /// The player deleted it: the folder it was in is there and holds others. A disk that is not plugged in
    /// looks like an empty folder, or like none, and what is outside these folders would not be found again.
    fn is_gone(&self, path: &str) -> bool {
        let path = Path::new(path);
        let holds = |folder: &&PathBuf| path.starts_with(folder);
        !path.is_file()
            && self
                .folders
                .iter()
                .find(holds)
                .is_some_and(|folder| fs::read_dir(folder).is_ok_and(|mut entries| entries.next().is_some()))
    }
}

impl Title {
    fn read(folder: &Path) -> Result<Self> {
        let list = |value: Option<Value>| match value {
            None => Ok(Vec::new()),
            Some(Value::Array(entries)) => Ok(entries),
            Some(_) => Err(anyhow::anyhow!("{}: dlc.json is not a list", folder.display())),
        };
        let updates = read_json(&folder.join("updates.json"))?.unwrap_or_default();
        Ok(Self { updates, dlc: list(read_json(&folder.join("dlc.json"))?)?, ..Self::default() })
    }

    fn known_updates(&self) -> Vec<String> {
        let paths = self.updates.get("paths").and_then(Value::as_array);
        paths.into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
    }

    /// `None`: it can stay. Which of two updates is the newer one, only Ryujinx can tell: it chooses by
    /// itself, and says so once.
    fn updates_now(&self, extras: &Extras) -> Option<Value> {
        let was = self.known_updates();
        let mut paths: Vec<String> = was.iter().filter(|path| !extras.is_gone(path)).cloned().collect();
        paths.extend(self.new_updates.iter().cloned());
        let selected = self.updates.get("selected").and_then(Value::as_str).unwrap_or_default();
        let selected = match paths.as_slice() {
            [] => String::new(),
            [one] => one.clone(),
            // The only one that is there, beside some on a disk that is not.
            _ if let [new] = self.new_updates.as_slice()
                && !was.iter().any(|path| Path::new(path).is_file()) =>
            {
                new.clone()
            }
            _ if self.new_updates.is_empty() && paths.iter().any(|path| path == selected) => selected.into(),
            _ => return None,
        };
        (paths != was).then(|| json!({"selected": selected, "paths": paths}))
    }

    fn dlc_now(&self, extras: &Extras) -> Option<Vec<Value>> {
        let is_kept = |entry: &&Value| path_of(entry).is_none_or(|path| !extras.is_gone(path));
        let now: Vec<Value> = self.dlc.iter().filter(is_kept).chain(&self.new_dlc).cloned().collect();
        (now != self.dlc).then_some(now)
    }
}

fn path_of(entry: &Value) -> Option<&str> {
    entry.get("path")?.as_str()
}

/// Brings `updates.json` and `dlc.json` in step with the folder. A remark for each file written.
///
/// Only the files neither of them names are opened: this runs before every launch.
pub fn refresh(ryujinx: &Path, deadline: &Deadline) -> Result<Vec<String>> {
    let games = ryujinx.join("games");
    let (mut titles, mut unreadable) = (BTreeMap::new(), BTreeSet::new());
    for entry in fs::read_dir(&games).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str().filter(|name| name.len() == 16) else { continue };
        let Ok(title) = u64::from_str_radix(name, 16) else { continue };
        match Title::read(&entry.path()) {
            Ok(found) => drop(titles.insert(title, found)),
            Err(error) => {
                log::warn!("switch: its updates and DLC are left alone: {}", error.words());
                unreadable.insert(title);
            }
        }
    }
    let known: BTreeSet<String> = titles
        .values()
        .flat_map(|title: &Title| {
            title.known_updates().into_iter().chain(title.dlc.iter().filter_map(path_of).map(str::to_owned))
        })
        .collect();
    let extras = extras(ryujinx)?;
    for file in &extras.files {
        let path = file.to_string_lossy().into_owned();
        if known.contains(&path) {
            continue;
        }
        let Some((game, extra)) = classify(file).filter(|(game, _)| !unreadable.contains(game)) else {
            continue;
        };
        let title = titles.entry(game).or_default();
        match extra {
            Extra::Update => title.new_updates.push(path),
            Extra::Dlc(entry) => title.new_dlc.push(json!({"path": path, "dlc_nca_list": [entry]})),
        }
    }
    let mut notes = Vec::new();
    for (game, title) in titles {
        let folder = games.join(format!("{game:016x}"));
        if let Some(updates) = title.updates_now(&extras)
            && write_json(&folder.join("updates.json"), &updates, deadline)?
        {
            let chosen = updates.get("selected").and_then(Value::as_str).map(Path::new);
            let name = chosen.and_then(Path::file_name).map_or("gone".into(), |name| name.to_string_lossy());
            notes.push(format!("{game:016X}: update {name}"));
        }
        if let Some(dlc) = title.dlc_now(&extras) {
            let count = dlc.len();
            if write_json(&folder.join("dlc.json"), &Value::Array(dlc), deadline)? {
                notes.push(format!("{game:016X}: {count} DLC"));
            }
        }
    }
    Ok(notes)
}

/// Every NSP of the folders Ryujinx looks in, by its settings.
fn extras(ryujinx: &Path) -> Result<Extras> {
    let config = read_json(&ryujinx.join("Config.json"))?.unwrap_or_default();
    let folders = config.get("autoload_dirs").and_then(Value::as_array);
    let mut found = BTreeSet::new();
    // With the separators of this system, as the lists already have them.
    let folders: Vec<PathBuf> = folders
        .into_iter()
        .flatten()
        .filter_map(|folder| Some(Path::new(folder.as_str()?).components().collect()))
        .collect();
    let mut left = folders.clone();
    while let Some(folder) = left.pop() {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            // Not through a link: it may lead back up.
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                left.push(path);
            } else if path.extension().is_some_and(|end| end.eq_ignore_ascii_case("nsp")) {
                found.insert(path);
            }
        }
    }
    Ok(Extras { files: found, folders })
}

#[cfg(test)]
pub mod tests {
    use std::time::Duration;

    use super::*;

    const GAME: u64 = 0x0100_1520_0002_2000;
    pub const UPDATE_TICKET: &str = "0100152000022800000000000000000b.tik";
    pub const DLC_TICKET: &str = "0100152000023001000000000000000b.tik";

    /// The head of an NSP with these files: all that is read of one.
    pub fn nsp(path: &Path, names: &[&str]) -> String {
        let (mut table, mut text) = (Vec::new(), Vec::new());
        for name in names {
            table.extend([0; 16]);
            table.extend(u32::try_from(text.len()).unwrap().to_le_bytes());
            table.extend([0; 4]);
            text.extend(name.bytes().chain([0]));
        }
        let mut bytes = b"PFS0".to_vec();
        bytes.extend(u32::try_from(names.len()).unwrap().to_le_bytes());
        bytes.extend(u32::try_from(text.len()).unwrap().to_le_bytes());
        bytes.extend([0; 4]);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        platform::files::write_atomically(path, &[bytes, table, text].concat()).unwrap();
        path.to_string_lossy().into_owned()
    }

    struct Pc(tempfile::TempDir);

    impl Pc {
        fn new() -> Self {
            let pc = Self(tempfile::tempdir().unwrap());
            fs::create_dir_all(pc.content()).unwrap();
            let config = json!({"autoload_dirs": [pc.content()]});
            assert!(write_json(&pc.0.path().join("Config.json"), &config, &soon()).unwrap());
            pc
        }

        fn content(&self) -> PathBuf {
            self.0.path().join("content")
        }

        fn file(&self, name: &str) -> PathBuf {
            self.0.path().join(format!("games/{GAME:016x}")).join(name)
        }

        fn read(&self, name: &str) -> Value {
            read_json(&self.file(name)).unwrap().unwrap()
        }

        fn refresh(&self) -> Vec<String> {
            refresh(self.0.path(), &soon()).unwrap()
        }
    }

    fn soon() -> Deadline {
        Deadline::after(Duration::from_secs(60))
    }

    #[test]
    fn an_update_and_a_dlc_are_written_as_ryujinx_does() {
        let pc = Pc::new();
        let update = nsp(&pc.content().join("MK8 v3.0.4.nsp"), &["a.nca", "b.cnmt.nca", UPDATE_TICKET]);
        let dlc = nsp(&pc.content().join("pack").join("BCP.nsp"), &["a3e0.nca", "1fa7.cnmt.nca", DLC_TICKET]);
        assert_eq!(refresh(pc.0.path(), &Deadline::after(Duration::ZERO)).unwrap(), Vec::<String>::new());
        assert!(!pc.file("updates.json").exists(), "nothing is written once the game has started");

        assert_eq!(pc.refresh().len(), 2);
        assert_eq!(pc.read("updates.json"), json!({"selected": update, "paths": [update]}));
        let content = json!({"path": "/a3e0.nca", "title_id": GAME + 0x1001, "is_enabled": true});
        assert_eq!(pc.read("dlc.json"), json!([{"path": dlc, "dlc_nca_list": [content]}]));
        assert_eq!(pc.refresh(), Vec::<String>::new());

        // The player plays without the update.
        let off = json!({"selected": "", "paths": [update]});
        write_json(&pc.file("updates.json"), &off, &soon()).unwrap();
        pc.refresh();
        assert_eq!(pc.read("updates.json"), off);
    }

    #[test]
    fn a_folder_that_changed_leaves_ryujinx_nothing_to_announce() {
        let pc = Pc::new();
        nsp(&pc.content().join("v3.0.1.nsp"), &[UPDATE_TICKET]);
        let one = nsp(&pc.content().join("one.nsp"), &["a.nca", DLC_TICKET]);
        pc.refresh();

        fs::remove_file(pc.content().join("v3.0.1.nsp")).unwrap();
        // Known: it is not opened again.
        platform::files::write_atomically(Path::new(&one), b"").unwrap();
        let new = nsp(&pc.content().join("MK8 [0100152000022800][v196608].nsp"), &["b.nca"]);
        let two = nsp(&pc.content().join("two.nsp"), &["c.nca", "0100152000023002000000000000000b.tik"]);
        pc.refresh();
        assert_eq!(pc.read("updates.json"), json!({"selected": new, "paths": [new]}));
        let dlc: Vec<Value> =
            pc.read("dlc.json").as_array().unwrap().iter().map(|dlc| dlc["path"].clone()).collect();
        assert_eq!(dlc, [json!(one), json!(two)]);

        let (updates, all) = (pc.read("updates.json"), pc.read("dlc.json"));
        let (here, unplugged) = (pc.content(), pc.content().with_extension("unplugged"));
        for is_mount_point_left in [false, true] {
            platform::files::replace_file(&here, &unplugged).unwrap();
            if is_mount_point_left {
                fs::create_dir(&here).unwrap();
            }
            assert_eq!(pc.refresh(), Vec::<String>::new());
            assert_eq!((pc.read("updates.json"), pc.read("dlc.json")), (updates.clone(), all.clone()));
            if is_mount_point_left {
                fs::remove_dir(&here).unwrap();
            }
            platform::files::replace_file(&unplugged, &here).unwrap();
        }

        for file in [&new, &one, &two] {
            fs::remove_file(file).unwrap();
        }
        fs::write(here.join("notes.txt"), "").unwrap();
        pc.refresh();
        assert_eq!(pc.read("updates.json"), json!({"selected": "", "paths": []}));
        assert_eq!(pc.read("dlc.json"), json!([]));

        // Added in Ryujinx from another disk, which is not plugged in.
        let elsewhere = json!({"selected": "/usb/v3.nsp", "paths": ["/usb/v3.nsp"]});
        write_json(&pc.file("updates.json"), &elsewhere, &soon()).unwrap();
        pc.refresh();
        assert_eq!(pc.read("updates.json"), elsewhere);
        let here = nsp(&pc.content().join("v2.nsp"), &[UPDATE_TICKET]);
        pc.refresh();
        assert_eq!(pc.read("updates.json"), json!({"selected": here, "paths": ["/usb/v3.nsp", here]}));
    }

    #[test]
    fn which_of_two_updates_is_the_newer_is_for_ryujinx_to_say() {
        let pc = Pc::new();
        let a = nsp(&pc.content().join("a.nsp"), &[UPDATE_TICKET]);
        pc.refresh();
        let b = nsp(&pc.content().join("b.nsp"), &["0100152000022800000000000000000c.tik"]);
        pc.refresh();
        assert_eq!(pc.read("updates.json")["paths"], json!([a]), "it must still find the new one");
        let gone = pc.content().join("c.nsp");
        write_json(&pc.file("updates.json"), &json!({"selected": b, "paths": [a, b, gone]}), &soon())
            .unwrap();
        pc.refresh();
        assert_eq!(pc.read("updates.json"), json!({"selected": b, "paths": [a, b]}));
    }

    #[test]
    fn what_is_not_clear_is_left_to_ryujinx() {
        let pc = Pc::new();
        nsp(&pc.content().join("a.nsp"), &[UPDATE_TICKET]);
        nsp(&pc.content().join("b.nsp"), &["0100152000022800000000000000000c.tik"]);
        nsp(&pc.content().join("no-ticket.nsp"), &["a.nca"]);
        nsp(&pc.content().join("whole.nsp"), &["a.nca", "b.cnmt.nca", "c.nca", "d.cnmt.nca", UPDATE_TICKET]);
        nsp(&pc.content().join("accent.nsp"), &["ééééééééééééééééééééééééé.tik"]);
        let cut = pc.content().join("cut [0100152000022800].nsp");
        nsp(&cut, &["a.nca", "b.cnmt.nca"]);
        assert!(names_in(&cut).len() == 2);
        let bytes = fs::read(&cut).unwrap();
        for bytes in [&bytes[..bytes.len() - 1], b"PFS0\xff\xff\xff\xff\xff\xff\xff\xff0000", b"garbage"] {
            platform::files::write_atomically(&cut, bytes).unwrap();
            assert_eq!(names_in(&cut), Vec::<String>::new());
        }
        fs::remove_file(cut).unwrap();
        assert_eq!(pc.refresh(), Vec::<String>::new());

        // A list that cannot be read is not an empty one.
        fs::remove_file(pc.content().join("b.nsp")).unwrap();
        fs::create_dir_all(pc.file("")).unwrap();
        platform::files::write_atomically(&pc.file("updates.json"), b"{").unwrap();
        assert_eq!(pc.refresh(), Vec::<String>::new());
        assert_eq!(fs::read(pc.file("updates.json")).unwrap(), b"{");
    }
}
