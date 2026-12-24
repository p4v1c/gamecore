//! What woke the PC: the kernel counts the signals of each device that may, and the one whose count moved
//! across the sleep is the one.

use std::{collections::BTreeMap, fs, path::Path};

use crate::WakeMark;

pub const FOLDER: &str = "/sys/class/wakeup";
/// Known after a light sleep (s2idle) only.
const INTERRUPT: &str = "/sys/power/pm_wakeup_irq";

/// `wakeup12`: its name and its count.
type Counts = BTreeMap<String, (String, u64)>;

pub fn mark(folder: &Path) -> WakeMark {
    WakeMark(serde_json::to_string(&counts(folder)).unwrap_or_default())
}

pub fn reason(folder: &Path, since: &WakeMark) -> Option<String> {
    let before: Counts = serde_json::from_str(&since.0).ok()?;
    let sources = moved(&before, &counts(folder));
    let interrupt = read(Path::new(INTERRUPT));
    let interrupt = if interrupt.is_empty() { interrupt } else { format!(" (interrupt {interrupt})") };
    (!sources.is_empty()).then(|| format!("{}{interrupt}", sources.join(", ")))
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).map(|text| text.trim().to_owned()).unwrap_or_default()
}

fn counts(folder: &Path) -> Counts {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let count = |entry: fs::DirEntry| {
        let path = entry.path();
        let count = read(&path.join("event_count")).parse().ok()?;
        let key = entry.file_name().to_string_lossy().into_owned();
        let (name, product) = (read(&path.join("name")), read(&path.join("device/product")));
        let name = if name.is_empty() { key.clone() } else { name };
        Some((key, (if product.is_empty() { name } else { format!("{name} ({product})") }, count)))
    };
    entries.filter_map(count).collect()
}

/// The most signals first. A source that was not there before proves nothing.
fn moved(before: &Counts, after: &Counts) -> Vec<String> {
    let mut moves: Vec<(u64, &str)> = after
        .iter()
        .filter_map(|(key, (name, count))| Some((count.checked_sub(before.get(key)?.1)?, name.as_str())))
        .filter(|(moves, _)| *moves > 0)
        .collect();
    moves.sort_by_key(|(moves, _)| std::cmp::Reverse(*moves));
    moves.into_iter().map(|(moves, name)| format!("{name} +{moves}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(folder: &Path, key: &str, name: &str, count: &str) {
        fs::create_dir_all(folder.join(key).join("device")).unwrap();
        fs::write(folder.join(key).join("name"), name).unwrap();
        fs::write(folder.join(key).join("event_count"), count).unwrap();
    }

    // spec 08 R61
    #[test]
    fn the_source_whose_count_moved_is_named() {
        let folder = tempfile::tempdir().unwrap();
        put(folder.path(), "wakeup1", "PWRB\n", "3\n");
        put(folder.path(), "wakeup2", "3-3", "7");
        fs::write(folder.path().join("wakeup2/device/product"), "Bluetooth Radio\n").unwrap();
        let before = mark(folder.path());
        assert_eq!(reason(folder.path(), &before), None);
        put(folder.path(), "wakeup1", "PWRB", "4");
        put(folder.path(), "wakeup2", "3-3", "9");
        put(folder.path(), "wakeup3", "new", "50");
        let reason = reason(folder.path(), &before).unwrap();
        assert!(reason.starts_with("3-3 (Bluetooth Radio) +2, PWRB +1"), "{reason}");
    }

    // spec 08 R61
    #[test]
    fn without_a_mark_nothing_is_blamed() {
        let folder = tempfile::tempdir().unwrap();
        put(folder.path(), "wakeup1", "PWRB", "4");
        assert_eq!(reason(folder.path(), &WakeMark::default()), None);
    }
}
