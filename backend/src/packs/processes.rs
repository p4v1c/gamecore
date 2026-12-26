//! What the sessions of several packs ask of the processes of the PC. Used by the code in `catalog/`.

use std::{thread, time::Duration};

use platform::Running;

pub const LOOK_EVERY: Duration = Duration::from_secs(2);

/// Counted in looks, never read off a clock: a game that is put aside stops this program too, and the hours it
/// slept are not time spent waiting.
pub fn wait(limit: Duration, mut is_done: impl FnMut() -> bool) -> bool {
    let mut waited = Duration::ZERO;
    while !is_done() {
        if waited >= limit {
            return false;
        }
        thread::sleep(if cfg!(test) { Duration::ZERO } else { LOOK_EVERY });
        waited += LOOK_EVERY;
    }
    true
}

/// The processes of a program and all that they started, parents first. A child is one only if it is younger:
/// Windows gives the number of a dead parent to a stranger.
pub fn family(running: &[Running], name: &str) -> Vec<u32> {
    let mut found: Vec<&Running> = running.iter().filter(|process| process.name == name).collect();
    let mut at = 0;
    while let Some(parent) = found.get(at).copied() {
        let is_child = |process: &&Running| process.parent == parent.pid && process.born >= parent.born;
        for child in running.iter().filter(is_child) {
            if !found.iter().any(|known| known.pid == child.pid) {
                found.push(child);
            }
        }
        at += 1;
    }
    found.into_iter().map(|process| process.pid).collect()
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn process(pid: u32, parent: u32, born: u64, path: &str) -> Running {
        let name = path.rsplit('\\').next().unwrap_or_default().to_lowercase();
        Running { pid, parent, born, name, path: path.into(), args: Vec::new() }
    }

    #[test]
    fn a_family_leaves_out_a_stranger_with_an_old_number() {
        let running = [
            process(1, 0, 1, "explorer.exe"),
            process(5, 1, 10, "steam.exe"),
            process(6, 5, 11, "steamwebhelper.exe"),
            process(7, 6, 12, "game.exe"),
            process(8, 5, 3, "old.exe"),
        ];
        assert_eq!(family(&running, "steam.exe"), [5, 6, 7]);
        assert!(family(&running, "none.exe").is_empty());
    }
}
