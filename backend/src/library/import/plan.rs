//! What would be copied, and where. The source is only ever read.

use std::{
    collections::{BTreeMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use platform::files;

use super::{ASIDE, DATABASE, Order, apply};
use crate::foundation::text;

/// Of Linux only. Carried over, but not put to use.
const LINUX_ONLY: [(&str, &str); 12] = [
    ("config/systems.json", "the tiles of Linux, with its launchers; the packs bring those of this PC"),
    ("config/systems.before-split.json", "the tiles of Linux, left by a split that was cut"),
    ("config/apps.json", "the application tiles of Linux; the packs bring those of this PC"),
    ("config/session.json", "a game that was running on Linux"),
    ("config/addons.json", "addons of Linux; install them again"),
    ("config/bios-folder.json", "where Linux filed its BIOS files; GameCore files them again here"),
    ("config/catalog.d", "your own packs, written for Linux"),
    ("config/controller-autoconfig.json", "pads as Linux names them"),
    ("addons", "the state of the Linux addons; install them again, then copy what you need"),
    ("logs", "logs of Linux"),
    ("volumes", "links to the disks of Linux"),
    ("emu/lutris", "Lutris launchers, written on Linux"),
];
const ALREADY_THERE: &str = "a file of that name is already in the destination; it was kept";
/// Above it, date and size say that two files are the same: reading a library of discs takes hours.
const READ_BELOW: u64 = 4 * 1024 * 1024;
/// An exFAT disk keeps the date to two seconds.
const SAME_DATE: Duration = Duration::from_secs(2);

/// Paths are relative, with `/`.
pub struct FileCopy {
    pub from: String,
    /// As the disk spells it, whatever its letters.
    pub source: PathBuf,
    pub to: String,
}

#[derive(Default)]
pub struct Plan {
    pub copies: Vec<FileCopy>,
    pub bytes: u64,
    /// Files put aside, by the reason.
    pub aside: BTreeMap<&'static str, Vec<String>>,
    pub renamed: Vec<(String, String)>,
    pub links: Vec<String>,
    pub unreadable: Vec<String>,
}

/// `safe_name`: a name this system accepts for a file.
pub fn make(order: &Order, safe_name: &dyn Fn(&str) -> String) -> Plan {
    let mut walk = Walk { order, safe_name, has_own_hours: has_own_hours(order), plan: Plan::default() };
    walk.folder(&order.source, "", "");
    // Its journal first: a database without the journal of a write that was cut is a damaged one.
    walk.plan.copies.sort_by_key(|copy| copy.from == DATABASE);
    walk.plan
}

/// SQLite plays back a journal into whatever database is beside it: the files of Linux go to their place all
/// together, or none does.
fn has_own_hours(order: &Order) -> bool {
    ["", "-journal", "-wal", "-shm"].iter().any(|end| {
        let name = format!("{DATABASE}{end}");
        let own = order.dest.join(&name);
        own.symlink_metadata().is_ok() && !is_same(&order.source.join(&name), &own)
    })
}

struct Walk<'a> {
    order: &'a Order,
    safe_name: &'a dyn Fn(&str) -> String,
    has_own_hours: bool,
    plan: Plan,
}

impl Walk<'_> {
    fn folder(&mut self, folder: &Path, from: &str, to: &str) {
        let entries =
            fs::read_dir(files::long_path(folder)).and_then(Iterator::collect::<io::Result<Vec<_>>>);
        let Ok(mut entries) = entries else {
            self.plan.unreadable.push(from.to_owned());
            return;
        };
        entries.sort_by_key(fs::DirEntry::file_name);
        let mut taken = HashSet::new();
        for entry in entries {
            let name = entry.file_name().to_string_lossy().into_owned();
            let entry_from = under(from, &name);
            let path = entry.path();
            if files::is_link(&path) {
                self.plan.links.push(entry_from);
                continue;
            }
            let new_name = self.free_name(&name, &mut taken);
            let entry_to = under(to, &new_name);
            if new_name != name {
                self.plan.renamed.push((entry_from.clone(), entry_to.clone()));
            }
            match entry.metadata() {
                Ok(about) if about.is_dir() => self.folder(&path, &entry_from, &entry_to),
                Ok(about) if about.is_file() => self.file(path, entry_from, entry_to, about.len()),
                // Gone, forbidden, or a pipe nobody would ever finish reading.
                _ => self.plan.unreadable.push(entry_from),
            }
        }
    }

    /// Two names of Linux may be one on Windows.
    fn free_name(&self, name: &str, taken: &mut HashSet<String>) -> String {
        let name = (self.safe_name)(name);
        let (stem, suffix) = (text::stem(&name), text::suffix(&name));
        let numbered = (2..).map(|number| format!("{stem} ({number}){suffix}"));
        let mut names = std::iter::once(name.clone()).chain(numbered);
        names.find(|name| taken.insert(name.to_lowercase())).unwrap_or(name)
    }

    fn file(&mut self, source: PathBuf, from: String, to: String, size: u64) {
        let linux_only = LINUX_ONLY.iter().find(|(path, _)| Path::new(&from).starts_with(path));
        let mut why = linux_only.map(|(_, why)| *why);
        if self.has_own_hours && from.starts_with(DATABASE) {
            why = Some(ALREADY_THERE);
        }
        let aside = under(ASIDE, &to);
        let (place, place_aside) = (self.order.dest.join(&to), self.order.dest.join(&aside));
        let is_there = files::long_path(&place).symlink_metadata().is_ok();
        // Copied by an earlier run, or put aside by it: beside a file of this PC, or as the original of one
        // whose paths were changed.
        if (why.is_some() || is_there) && is_same(&source, &place_aside) {
            return;
        }
        if why.is_none() && is_same(&source, &place) {
            if !self.speaks_of_linux(&source, &to) {
                return;
            }
        } else if why.is_none() && is_there {
            why = Some(ALREADY_THERE);
        }
        if let Some(why) = why {
            self.plan.aside.entry(why).or_default().push(from.clone());
        }
        self.plan.bytes += size;
        self.plan.copies.push(FileCopy { from, source, to: if why.is_some() { aside } else { to } });
    }

    /// Copied as it was, by a run that was given another `--linux-root` for example.
    fn speaks_of_linux(&self, source: &Path, to: &str) -> bool {
        apply::is_settings(to)
            && apply::with_new_paths(self.order, source).is_ok_and(|moved| moved.bytes.is_some())
    }
}

fn under(folder: &str, name: &str) -> String {
    if folder.is_empty() { name.to_owned() } else { format!("{folder}/{name}") }
}

/// Settings and saves are read too.
pub fn is_same(a: &Path, b: &Path) -> bool {
    let about = |path: &Path| -> io::Result<(u64, SystemTime)> {
        let about = fs::metadata(files::long_path(path))?;
        Ok((about.len(), about.modified()?))
    };
    let (Ok((size, a_date)), Ok((b_size, b_date))) = (about(a), about(b)) else { return false };
    let apart = a_date.duration_since(b_date).unwrap_or_else(|error| error.duration());
    if size != b_size || apart > SAME_DATE {
        return false;
    }
    let read = |path| fs::read(files::long_path(path)).ok();
    size > READ_BELOW || read(a).is_some_and(|bytes| Some(bytes) == read(b))
}
