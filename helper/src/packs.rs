//! The system's packages and the udev rules of a pack, as root's own copy of the catalogue names them.

use std::{collections::BTreeSet, fs, io, time::Duration};

use serde_json::Value;

use crate::root::Root;

const CATALOGUE: &str = "usr/lib/gamecore/catalog";
/// Those that were not there before us, one name a line. The uninstaller reads it.
const BROUGHT: &str = "var/lib/gamecore/helper-packages";
const PACMAN: &str = "/usr/bin/pacman";
const UDEVADM: &str = "/usr/bin/udevadm";
/// A driver and an emulator on a slow line.
const LIMIT: Duration = Duration::from_secs(30 * 60);
const SHORT_LIMIT: Duration = Duration::from_secs(30);

pub struct Packs {
    root: Root,
    /// What pacman answers to a question. Another one in a test.
    #[cfg(test)]
    installed: Option<BTreeSet<String>>,
}

type Names = BTreeSet<String>;

impl Packs {
    pub fn new(root: Root) -> Self {
        Self {
            root,
            #[cfg(test)]
            installed: None,
        }
    }

    pub fn install(&self, pack: &str) -> Result<(), String> {
        let packages = self.packages(pack)?;
        let installed = self.installed()?;
        let new: Names = packages.difference(&installed).cloned().collect();
        if new.is_empty() {
            return Ok(());
        }
        // Before they come: a cut in the middle must not make them somebody else's.
        let brought = self.brought()?;
        self.note(&brought.union(&new).cloned().collect())?;
        if self.pacman("-S", &["--needed"], &new).is_ok() {
            return Ok(());
        }
        // The mirrors keep the last version only, and this PC knows the list of the day it was installed. Never
        // that list alone: a package of today beside libraries of last year does not start.
        println!("The packages of this PC are old: all of them are brought up to date");
        let came = self.pacman("-Syu", &["--needed"], &new);
        if came.is_err()
            && let Ok(installed) = self.installed()
        {
            // What did not come is not ours: the owner may bring it one day.
            let ours = new.intersection(&installed).cloned();
            self.note(&brought.iter().cloned().chain(ours).collect())?;
        }
        came
    }

    /// Only what we brought, and no other pack that is installed needs.
    pub fn remove(&self, pack: &str) -> Result<(), String> {
        let (packages, installed) = (self.packages(pack)?, self.installed()?);
        let brought = self.brought()?;
        let ours: Names = packages.intersection(&brought).cloned().collect();
        let going: Names = ours
            .intersection(&installed)
            .filter(|name| !self.is_needed_elsewhere(name, &packages, &installed))
            .cloned()
            .collect();
        if !going.is_empty() {
            self.pacman("-Rs", &[], &going)?;
        }
        let gone = |name: &String| ours.contains(name) && (going.contains(name) || !installed.contains(name));
        self.note(&brought.into_iter().filter(|name| !gone(name)).collect())
    }

    /// One file for a pack, written whole: a second install does not make it longer.
    pub fn write_rules(&self, pack: &str) -> Result<(), String> {
        let rules = rules_of(&self.read(pack)?)?;
        let file = format!("etc/udev/rules.d/99-gamecore-{pack}.rules");
        let present = fs::read_to_string(self.root.file(&file)).unwrap_or_default();
        if present == rules {
            return Ok(());
        }
        if rules.is_empty() {
            fs::remove_file(self.root.file(&file)).map_err(|error| format!("{file}: {error}"))?;
        } else {
            self.root.write(&file, &rules)?;
        }
        self.root.run(UDEVADM, &["control", "--reload-rules"], SHORT_LIMIT)?;
        self.root.run(UDEVADM, &["trigger"], SHORT_LIMIT)
    }

    fn pacman(&self, order: &str, options: &[&str], names: &Names) -> Result<(), String> {
        #[cfg(test)]
        if self.installed.is_some() {
            return Err("a test brings nothing".to_owned());
        }
        let mut words = vec![order, "--noconfirm"];
        words.extend(options);
        // Whatever comes after is a name, and none of them an option.
        words.push("--");
        words.extend(names.iter().map(String::as_str));
        self.root.run(PACMAN, &words, LIMIT)
    }

    fn installed(&self) -> Result<Names, String> {
        #[cfg(test)]
        if let Some(installed) = &self.installed {
            return Ok(installed.clone());
        }
        let answer = self.root.answer(PACMAN, &["-Qq"])?;
        let names: Names = answer.lines().map(|name| name.trim().to_owned()).collect();
        if names.is_empty() { Err("pacman does not say what is installed".to_owned()) } else { Ok(names) }
    }

    fn is_needed_elsewhere(&self, name: &str, mine: &Names, installed: &Names) -> bool {
        let Ok(folder) = fs::read_dir(self.root.file(CATALOGUE)) else { return true };
        folder.flatten().any(|entry| {
            let other = entry.file_name().to_str().and_then(|id| self.packages(id).ok());
            other.is_some_and(|other| {
                // One that has nothing of its own is the same program under another name, and goes with it.
                other.contains(name) && other.is_subset(installed) && !other.is_subset(mine)
            })
        })
    }

    fn brought(&self) -> Result<Names, String> {
        match fs::read_to_string(self.root.file(BROUGHT)) {
            Ok(text) => Ok(text.lines().filter(|line| !line.is_empty()).map(str::to_owned).collect()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Names::new()),
            Err(error) => Err(format!("{BROUGHT}: {error}")),
        }
    }

    fn note(&self, names: &Names) -> Result<(), String> {
        self.root.write(BROUGHT, &names.iter().map(|name| format!("{name}\n")).collect::<String>())
    }

    fn read(&self, pack: &str) -> Result<Value, String> {
        let file = self.root.file(CATALOGUE).join(pack).join("pack.json");
        let text = fs::read(&file).map_err(|_| format!("GameCore has no pack named {pack}"))?;
        serde_json::from_slice(&text).map_err(|error| format!("{}: {error}", file.display()))
    }

    fn packages(&self, pack: &str) -> Result<Names, String> {
        let found = self.read(pack)?;
        let install = found.pointer("/linux/install");
        let is_of_pacman = install.and_then(|it| it.get("provider")).is_some_and(|it| it == "pacman");
        let named = [
            install.filter(|_| is_of_pacman).and_then(|it| it.get("packages")),
            found.pointer("/linux/packages/pacman"),
        ];
        let words = named.into_iter().flatten().filter_map(Value::as_array).flatten();
        let names: Names = words.filter_map(|word| word.as_str().map(str::to_owned)).collect();
        if names.is_empty() {
            return Err(format!("{pack} needs no package of the system"));
        }
        match names.iter().find(|name| !is_package(name)) {
            Some(name) => Err(format!("{pack} names '{name}', which is not a package")),
            None => Ok(names),
        }
    }
}

fn is_package(name: &str) -> bool {
    name.bytes().next().is_some_and(|first| first.is_ascii_alphanumeric())
        && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"@._+-".contains(&byte))
}

fn rules_of(pack: &Value) -> Result<String, String> {
    let devices = [pack.pointer("/linux/usb"), pack.get("usb")].into_iter().flatten();
    let mut text = String::new();
    for rule in devices.filter_map(Value::as_array).flatten().filter_map(|it| it.get("udevRule")?.as_str()) {
        if rule.contains(char::is_control) {
            return Err("a udev rule of this pack is more than one line".to_owned());
        }
        if !text.lines().any(|line| line == rule) {
            text += rule;
            text.push('\n');
        }
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn pc(installed: &[&str]) -> (tempfile::TempDir, Packs) {
        let folder = tempfile::tempdir().unwrap();
        let pack = |id: &str, content: Value| {
            let home = folder.path().join(CATALOGUE).join(id);
            fs::create_dir_all(&home).unwrap();
            fs::write(home.join("pack.json"), content.to_string()).unwrap();
        };
        let retroarch = |core: &str| json!({"linux": {"install": {"provider": "pacman", "packages": ["retroarch", core]}}});
        pack("nes", retroarch("libretro-mesen"));
        pack("fds", retroarch("libretro-mesen"));
        pack("megadrive", retroarch("libretro-genesis"));
        pack("ppsspp", json!({"linux": {"install": {"provider": "flatpak", "appIds": ["x"]}}}));
        pack("bad", retroarch("--root=/tmp"));
        let rule = r#"KERNEL=="hidraw*", MODE="0660""#;
        pack("gun", json!({"usb": [{"udevRule": rule}, {"udevRule": rule}, {"note": "none"}]}));
        pack("evil", json!({"usb": [{"udevRule": "A\nRUN+=\"x\""}]}));
        let mut packs = Packs::new(Root::at(folder.path()));
        packs.installed = Some(installed.iter().map(|name| (*name).to_owned()).collect());
        (folder, packs)
    }

    fn names(names: &[&str]) -> Names {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn only_the_packages_of_the_catalogue_are_asked_for() {
        let (_folder, packs) = pc(&[]);
        assert_eq!(packs.packages("nes").unwrap(), names(&["libretro-mesen", "retroarch"]));
        for refused in ["ppsspp", "nothing", "bad"] {
            assert!(packs.packages(refused).is_err(), "{refused}");
        }
    }

    // spec 07 R43
    #[test]
    fn what_was_there_before_is_never_noted_nor_removed() {
        let (_folder, packs) = pc(&["retroarch", "libretro-mesen"]);
        packs.install("nes").unwrap();
        assert!(packs.brought().unwrap().is_empty());
        packs.remove("nes").unwrap();
        assert_eq!(packs.installed().unwrap().len(), 2);
    }

    // spec 07 R43
    #[test]
    fn what_did_not_come_is_not_ours() {
        let (_folder, packs) = pc(&["retroarch"]);
        packs.note(&names(&["other"])).unwrap();
        assert!(packs.install("nes").is_err());
        assert_eq!(packs.brought().unwrap(), names(&["other"]));
    }

    #[test]
    fn a_package_another_pack_uses_stays_and_the_same_program_goes() {
        let (_folder, packs) = pc(&["retroarch", "libretro-mesen", "libretro-genesis"]);
        let (mine, installed) = (packs.packages("nes").unwrap(), packs.installed().unwrap());
        assert!(packs.is_needed_elsewhere("retroarch", &mine, &installed));
        assert!(!packs.is_needed_elsewhere("libretro-mesen", &mine, &installed));
        let without = names(&["retroarch", "libretro-mesen"]);
        assert!(!packs.is_needed_elsewhere("retroarch", &mine, &without));
    }

    // spec 07 R44
    #[test]
    fn a_rule_is_written_once_and_is_one_line() {
        let (_folder, packs) = pc(&[]);
        let rules = rules_of(&packs.read("gun").unwrap()).unwrap();
        assert_eq!(rules, "KERNEL==\"hidraw*\", MODE=\"0660\"\n");
        packs.root.write("etc/udev/rules.d/99-gamecore-gun.rules", &rules).unwrap();
        // Nothing differs: nothing is written, and udev is not asked.
        packs.write_rules("gun").unwrap();
        assert!(packs.write_rules("evil").is_err());
        packs.write_rules("nes").unwrap();
    }
}
