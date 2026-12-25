//! `hostAccess` of a pack: rights of the PC its programs need, each one written here and none in a pack.
//!
//! `uinput` lets the player's account make a pad of its own, and the installer already put that account in
//! the group `input`. `gamemode` lets GameMode raise the priority of a game.

use std::{fs, time::Duration};

use serde_json::Value;

use crate::{packs::Packs, root::Root};

const MODULE: (&str, &str) = ("etc/modules-load.d/gamecore-uinput.conf", "uinput\n");
/// The uninstaller deletes every `gamecore-` rule.
const RULE: (&str, &str) = (
    "etc/udev/rules.d/70-gamecore-uinput.rules",
    "KERNEL==\"uinput\", SUBSYSTEM==\"misc\", GROUP=\"input\", MODE=\"0660\", TAG+=\"uaccess\"\n",
);
const GROUP: &str = "gamemode";
/// There once we put the player in that group. The uninstaller reads it too.
const JOINED: &str = "var/lib/gamecore/helper-gamemode";
/// What the installer noted, the name of the player's account among it.
const RECORD: &str = "var/lib/gamecore/install-manifest.json";
const LIMIT: Duration = Duration::from_secs(30);

pub fn give(packs: &Packs, pack: &str) -> Result<(), String> {
    let (root, asked) = (&packs.root, wanted(packs, pack)?);
    if asked.uinput {
        let is_same = |(file, text): (&str, &str)| {
            fs::read_to_string(root.file(file)).is_ok_and(|present| present == text)
        };
        if !is_same(MODULE) || !is_same(RULE) {
            root.write(MODULE.0, MODULE.1)?;
            root.write(RULE.0, RULE.1)?;
            root.run("/usr/bin/modprobe", &["uinput"], LIMIT)?;
            tell_udev(root)?;
        }
    }
    if asked.gamemode {
        let player = player(root)?;
        let groups = root.answer("/usr/bin/id", &["-nG", "--", &player])?;
        if !groups.split_whitespace().any(|group| group == GROUP) {
            // Before the change: a cut in the middle must not make it somebody else's.
            root.write(JOINED, &format!("{player}\n"))?;
            root.run("/usr/bin/gpasswd", &["-a", &player, GROUP], LIMIT)?;
        }
    }
    Ok(())
}

/// The server asks once no other pack on the grid needs it.
pub fn take_back(packs: &Packs, pack: &str) -> Result<(), String> {
    let (root, asked) = (&packs.root, wanted(packs, pack)?);
    if asked.uinput {
        let had = [root.remove(MODULE.0)?, root.remove(RULE.0)?];
        if had.contains(&true) {
            tell_udev(root)?;
        }
    }
    if asked.gamemode && root.file(JOINED).exists() {
        // Refused when the group went with its package.
        let _ = root.run("/usr/bin/gpasswd", &["-d", &player(root)?, GROUP], LIMIT);
        root.remove(JOINED)?;
    }
    Ok(())
}

struct Wanted {
    uinput: bool,
    gamemode: bool,
}

fn wanted(packs: &Packs, pack: &str) -> Result<Wanted, String> {
    let found = packs.read(pack)?;
    let has = |name: &str| found.pointer(&format!("/linux/hostAccess/{name}")) == Some(&Value::Bool(true));
    let wanted = Wanted { uinput: has("uinput"), gamemode: has("gamemode") };
    if !wanted.uinput && !wanted.gamemode {
        return Err(format!("{pack} asks for no right of the PC"));
    }
    Ok(wanted)
}

/// Never from the caller.
fn player(root: &Root) -> Result<String, String> {
    let text = fs::read(root.file(RECORD)).map_err(|error| format!("{RECORD}: {error}"))?;
    let record: Value = serde_json::from_slice(&text).map_err(|error| format!("{RECORD}: {error}"))?;
    let name = record.pointer("/settings/ConsoleUser").and_then(Value::as_str).unwrap_or_default();
    if name.is_empty() || name.starts_with('-') || name == "root" {
        return Err(format!("{RECORD} does not name the player's account"));
    }
    Ok(name.to_owned())
}

pub fn tell_udev(root: &Root) -> Result<(), String> {
    root.run("/usr/bin/udevadm", &["control", "--reload-rules"], LIMIT)?;
    root.run("/usr/bin/udevadm", &["trigger"], LIMIT)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::packs::CATALOGUE;

    #[test]
    fn a_right_is_given_by_name_and_taken_back_whole() {
        let folder = tempfile::tempdir().unwrap();
        let put = |path: &str, content: Value| {
            let file = folder.path().join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, content.to_string()).unwrap();
        };
        let pack = |id: &str, access: Value| {
            put(&format!("{CATALOGUE}/{id}/pack.json"), json!({"linux": {"hostAccess": access}}));
        };
        pack("lutris", json!({"uinput": true, "gamemode": true}));
        pack("other", json!({"ptrace": true, "uinput": "yes"}));
        let packs = Packs::new(Root::at(folder.path()));
        let is_there = |path: &str| folder.path().join(path).exists();

        // Whose account it is comes from root's own record, and nothing else will do.
        assert!(give(&packs, "lutris").is_err() && !is_there(JOINED));
        for wrong in ["", "root", "-a"] {
            put(RECORD, json!({"settings": {"ConsoleUser": wrong}}));
            assert!(give(&packs, "lutris").is_err() && !is_there(JOINED), "{wrong}");
        }
        put(RECORD, json!({"settings": {"ConsoleUser": "player"}}));
        give(&packs, "lutris").unwrap();
        assert_eq!(fs::read_to_string(folder.path().join(RULE.0)).unwrap(), RULE.1);
        assert!(is_there(MODULE.0) && is_there(JOINED));
        take_back(&packs, "lutris").unwrap();
        assert!(!is_there(RULE.0) && !is_there(MODULE.0) && !is_there(JOINED));
        take_back(&packs, "lutris").unwrap();
        for refused in ["other", "nothing"] {
            assert!(give(&packs, refused).is_err() && take_back(&packs, refused).is_err(), "{refused}");
        }
    }
}
