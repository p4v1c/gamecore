//! Whether a screen shows something, as the kernel says it: `connected` once the TV was found again after a
//! sleep, `enabled` once it has a mode, `On` once it is lit. No display needs to answer for this.

use std::{
    fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

pub const CONNECTORS: &str = "/sys/class/drm";
const LOOK_EVERY: Duration = Duration::from_millis(200);

/// `false`: `limit` passed. A PC without any connector is not waited for.
pub fn wait_until_lit(folder: &Path, limit: Duration) -> bool {
    let end = Instant::now() + limit;
    loop {
        let connectors = connectors(folder);
        if connectors.is_empty() || connectors.iter().any(|connector| is_lit(connector)) {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        thread::sleep(LOOK_EVERY);
    }
}

/// `card0-HDMI-A-1`, and not `card0` or `renderD128`.
fn connectors(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let is_connector = |path: &PathBuf| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        name.starts_with("card") && name.contains('-') && path.join("status").exists()
    };
    entries.map(|entry| entry.path()).filter(is_connector).collect()
}

fn is_lit(connector: &Path) -> bool {
    let read = |name| fs::read_to_string(connector.join(name)).unwrap_or_default();
    // Some drivers have no `dpms`.
    read("status").trim() == "connected"
        && read("enabled").trim() == "enabled"
        && ["On", ""].contains(&read("dpms").trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHORT: Duration = Duration::from_millis(1);
    const LONG: Duration = Duration::from_secs(10);

    fn put(folder: &Path, status: &str, enabled: &str, dpms: &str) {
        let connector = folder.join("card1-HDMI-A-1");
        fs::create_dir_all(&connector).unwrap();
        for (name, value) in [("enabled", enabled), ("dpms", dpms), ("status", status)] {
            fs::write(connector.join(name), format!("{value}\n")).unwrap();
        }
    }

    // spec 08 R53
    #[test]
    fn a_lit_screen_and_a_pc_without_any_are_not_waited_for() {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir(folder.path().join("card1")).unwrap();
        assert!(wait_until_lit(folder.path(), SHORT));
        assert!(wait_until_lit(&folder.path().join("absent"), SHORT));
        put(folder.path(), "connected", "enabled", "On");
        assert!(wait_until_lit(folder.path(), SHORT));
    }

    // spec 08 R53
    #[test]
    fn a_dark_screen_is_waited_for_and_given_up() {
        let folder = tempfile::tempdir().unwrap();
        for (status, enabled, dpms) in [
            ("disconnected", "enabled", "On"),
            ("connected", "disabled", "On"),
            ("connected", "enabled", "Off"),
        ] {
            put(folder.path(), status, enabled, dpms);
            assert!(!wait_until_lit(folder.path(), SHORT), "{status} {enabled} {dpms}");
        }
        let start = Instant::now();
        let of_kernel = folder.path().to_owned();
        let kernel = thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            put(&of_kernel, "connected", "enabled", "On");
        });
        assert!(wait_until_lit(folder.path(), LONG));
        assert!(start.elapsed() < LONG);
        kernel.join().unwrap();
    }
}
