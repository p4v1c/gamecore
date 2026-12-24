//! What would be copied, and where. The source is only ever read.

use std::{
    collections::{BTreeMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use platform::files;

use super::ASIDE;
use crate::foundation::text;

/// Of Linux only. Carried over, but not put to use.
const LINUX_ONLY: [(&str, &str); 11] = [
    ("config/systems.json", "the tiles of Linux, with its launchers; the packs bring those of this PC"),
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
pub fn make(source: &Path, dest: &Path, safe_name: &dyn Fn(&str) -> String) -> Plan {
    let mut walk = Walk { dest, safe_name, plan: Plan::default() };
    walk.folder(source, "", "");
    walk.plan
}

struct Walk<'a> {
    dest: &'a Path,
    safe_name: &'a dyn Fn(&str) -> String,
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
        let aside = under(ASIDE, &to);
        if is_same(&source, &self.dest.join(if why.is_some() { &aside } else { &to })) {
            return;
        }
        if why.is_none() && files::long_path(&self.dest.join(&to)).symlink_metadata().is_ok() {
            why = Some(ALREADY_THERE);
        }
        if let Some(why) = why {
            self.plan.aside.entry(why).or_default().push(from.clone());
        }
        self.plan.bytes += size;
        self.plan.copies.push(FileCopy { from, source, to: if why.is_some() { aside } else { to } });
    }
}

fn under(folder: &str, name: &str) -> String {
    if folder.is_empty() { name.to_owned() } else { format!("{folder}/{name}") }
}

/// Copied by an earlier run. Settings and saves are read too.
fn is_same(a: &Path, b: &Path) -> bool {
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
