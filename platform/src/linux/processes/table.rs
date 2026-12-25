//! What `/proc` says of the processes: who started whom, in which group.

use std::{
    collections::{BTreeSet, HashMap},
    ffi::OsStr,
    fs,
    os::unix::ffi::OsStrExt,
};

use rustix::process::Pid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub pid: i32,
    pub parent: i32,
    pub group: i32,
    /// In clock ticks since the boot.
    pub start: u64,
    /// Ended, and not yet asked about by its parent.
    pub is_zombie: bool,
}

/// This boot's id. Empty when the system does not say.
pub fn boot_id() -> String {
    fs::read_to_string("/proc/sys/kernel/random/boot_id").map(|id| id.trim().to_owned()).unwrap_or_default()
}

pub fn row(pid: i32) -> Option<Row> {
    // A name may be any bytes.
    let stat = fs::read(format!("/proc/{pid}/stat")).ok()?;
    parse(pid, &String::from_utf8_lossy(&stat))
}

/// Frozen, as `Tree::suspend` leaves it.
pub fn is_stopped(pid: i32) -> bool {
    let stat = fs::read(format!("/proc/{pid}/stat")).unwrap_or_default();
    String::from_utf8_lossy(&stat).rsplit_once(')').is_some_and(|(_, fields)| fields.starts_with(" T "))
}

/// The name, between brackets, may itself hold spaces and brackets: the fields are counted after the last one.
fn parse(pid: i32, stat: &str) -> Option<Row> {
    let mut fields = stat.rsplit_once(')')?.1.split_ascii_whitespace();
    let state = fields.next()?;
    let parent = fields.next()?.parse().ok()?;
    let group = fields.next()?.parse().ok()?;
    // Field 22 of the line; the group is field 5.
    let start = fields.nth(16)?.parse().ok()?;
    Some(Row { pid, parent, group, start, is_zombie: matches!(state, "Z" | "X") })
}

pub fn every_row() -> Vec<Row> {
    let entries = fs::read_dir("/proc").into_iter().flatten().flatten();
    let pids = entries.filter_map(|entry| entry.file_name().to_str()?.parse().ok());
    pids.filter_map(row).collect()
}

/// The living processes of a group, and all that they started. `flatpak run` in a wrapper moves the sandbox
/// into a group of its own: the group alone would miss the game.
pub fn family(rows: &[Row], group: i32) -> Vec<Row> {
    let mut children: HashMap<i32, Vec<&Row>> = HashMap::new();
    for row in rows {
        children.entry(row.parent).or_default().push(row);
    }
    let mut todo: Vec<&Row> = rows.iter().filter(|row| row.group == group).collect();
    let mut seen = BTreeSet::new();
    let mut found = Vec::new();
    while let Some(row) = todo.pop() {
        if seen.insert(row.pid) {
            todo.extend(children.get(&row.pid).into_iter().flatten());
            if !row.is_zombie {
                found.push(*row);
            }
        }
    }
    found
}

/// Whether the process was started with `NAME=value` in its environment. Those of others cannot be read.
pub fn has_variable(pid: i32, variable: &OsStr) -> bool {
    fs::read(format!("/proc/{pid}/environ"))
        .is_ok_and(|all| all.split(|byte| *byte == 0).any(|one| one == variable.as_bytes()))
}

/// A number that can be signalled: never 0 or 1, which mean "everybody" to `kill`.
pub fn signalled(number: i32) -> Option<Pid> {
    (number > 1).then(|| Pid::from_raw(number)).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 05 R36
    #[test]
    fn the_start_is_read_after_a_name_with_spaces_and_brackets() {
        let stat = "42 (a) b (c) S 7 42 42 0 -1 4194560 1 0 0 0 0 0 0 0 20 0 1 0 987654 1 2 3";
        let row = parse(42, stat).unwrap();
        assert_eq!((row.parent, row.group, row.start, row.is_zombie), (7, 42, 987_654, false));
        assert_eq!(parse(42, "42 (short) S 1"), None);
    }

    #[test]
    fn a_family_is_a_group_and_all_it_started() {
        let row = |pid, parent, group| Row { pid, parent, group, start: 0, is_zombie: false };
        let ended = Row { is_zombie: true, ..row(13, 10, 10) };
        let rows = [row(1, 0, 1), row(10, 1, 10), row(11, 10, 11), row(12, 11, 11), ended, row(20, 1, 20)];
        let mut pids: Vec<_> = family(&rows, 10).iter().map(|row| row.pid).collect();
        pids.sort_unstable();
        assert_eq!(pids, [10, 11, 12]);
    }
}
