//! The programs of GameCore that root runs, in a folder only root writes, and the commands people type.
//!
//! They are copied from the program folder, which becomes root's first: in an install of the edition before,
//! it was the player's.

use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::Path,
};

use anyhow::{Context, Result, bail};
use platform::Os;
use serde_json::Value;

use super::{
    file_steps::text,
    pc::{Pc, fill, refuse_a_place_of_others},
    written::{Wanted, write},
};
use crate::{
    record::Record,
    release::{self, OF_THE_PLAYER},
    settings::{Settings, is_id},
    system::{Say, Step},
    update::plan,
};

pub const FOLDER: &str = "/usr/lib/gamecore";
pub const CATALOGUE: &str = "/usr/lib/gamecore/catalog";
pub const SETUP: &str = "/usr/lib/gamecore/gamecore-setup";
pub const SESSION: &str = "/usr/lib/gamecore/gamecore-session";
const SANDBOX: &str = "shell/chrome-sandbox";
/// Root's rights, for whoever starts it.
const SANDBOX_MODE: u32 = 0o4755;
const PROGRAM_MODE: u32 = 0o755;
const PROGRAMS: [&str; 3] = ["gamecore-helper", "gamecore-setup", "gamecore-session"];
/// Where the server downloads. The unit of the update reads nothing else.
pub const DOWNLOADS: &str = "/var/cache/gamecore";

pub struct RootPrograms(pub Pc);

/// The packs of a catalogue: those whose name can be an argument.
pub fn packs_of(catalogue: &Path) -> Result<Vec<(String, Value)>> {
    pack_files(catalogue)?
        .into_iter()
        .map(|(id, bytes)| {
            let pack = serde_json::from_slice(&bytes).with_context(|| format!("the pack {id}"))?;
            Ok((id, pack))
        })
        .collect()
}

fn pack_files(catalogue: &Path) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut packs = BTreeMap::new();
    let Ok(entries) = fs::read_dir(catalogue) else { return Ok(packs) };
    for entry in entries {
        let entry = entry?;
        let file = entry.path().join("pack.json");
        if let Some(id) = entry.file_name().to_str().filter(|name| is_id(name))
            && file.is_file()
        {
            packs.insert(id.to_owned(), fs::read(&file).with_context(|| file.display().to_string())?);
        }
    }
    Ok(packs)
}

fn commands(settings: &Settings) -> Result<Vec<Wanted>> {
    let mut files =
        vec![Wanted::new("/etc/systemd/system/gamecore-update.service", text!("gamecore-update.service"))];
    for (name, content) in [
        ("gamecore-addon", text!("bin/gamecore-addon")),
        ("gamecore-app", text!("bin/gamecore-app")),
        ("gamecore-emu", text!("bin/gamecore-emu")),
        ("gamecore-port", text!("bin/gamecore-port")),
        ("gamecore-session-select", text!("bin/gamecore-session-select")),
        ("gamecore-setup", text!("bin/gamecore-setup")),
    ] {
        files.push(Wanted::program(&format!("/usr/local/bin/{name}"), fill(content, settings)?));
    }
    Ok(files)
}

impl RootPrograms {
    /// The one of the release, which somebody else than root may start.
    fn is_as_in(&self, root: &Path, name: &str) -> bool {
        let read = |path: &Path| fs::read(path).ok();
        let (source, copy) =
            (read(&root.join(release::program(Os::Linux, name))), self.0.file(FOLDER).join(name));
        source.is_some()
            && source == read(&copy)
            && fs::metadata(copy).is_ok_and(|found| found.mode() & 0o7777 == PROGRAM_MODE)
    }

    /// Root's from now on: the folder itself, so that nobody puts another `bin` there. What the release put in
    /// it is root's already, and what is not is refused below rather than taken for root's. The folders of the
    /// player inside stay the player's.
    fn take_program_folder(&self, settings: &Settings) -> Result<()> {
        let root = &settings.root;
        if settings.root == settings.data {
            for name in OF_THE_PLAYER {
                let folder = root.join(name);
                if !folder.exists() {
                    fs::create_dir(&folder).with_context(|| folder.display().to_string())?;
                    self.0.system.give_to_player(settings, &folder)?;
                }
            }
        }
        let path = root.to_string_lossy();
        self.0.must("chown", &["-h", "root:root", "--", &path])?;
        self.0.must("chmod", &["u=rwx,go=rx", "--", &path]).map(drop)
    }

    fn is_sandbox_armed(root: &Path) -> bool {
        fs::metadata(root.join(SANDBOX)).map_or(true, |found| found.mode() & 0o7777 == SANDBOX_MODE)
    }

    /// Chromium draws its pages apart with it, where the kernel lets no account do so by itself.
    fn arm_the_sandbox(&self, root: &Path) -> Result<()> {
        let sandbox = root.join(SANDBOX);
        if sandbox.is_file() {
            refuse_a_place_of_others(&sandbox)?;
            // Flushed: a power cut in the next seconds would take the rights away again.
            fs::File::open(&sandbox)
                .and_then(|file| {
                    file.set_permissions(fs::Permissions::from_mode(SANDBOX_MODE))?;
                    file.sync_all()
                })
                .with_context(|| sandbox.display().to_string())?;
        }
        Ok(())
    }

    fn copy_catalogue(&self, root: &Path) -> Result<()> {
        let (place, beside) = (self.0.file(CATALOGUE), self.0.file("/usr/lib/gamecore/catalog.new"));
        plan::remove(&beside)?;
        fs::create_dir_all(&beside)?;
        for (id, bytes) in pack_files(&root.join("catalog"))? {
            // It says which packages the helper may bring.
            refuse_a_place_of_others(&root.join("catalog").join(&id).join("pack.json"))?;
            write(&beside.join(id).join("pack.json"), &bytes, 0o644)?;
        }
        plan::remove(&place)?;
        fs::rename(&beside, &place).with_context(|| place.display().to_string())
    }
}

impl Step for RootPrograms {
    fn name(&self) -> &'static str {
        "root-programs"
    }

    fn label(&self) -> &'static str {
        "Commands"
    }

    fn plan(&self, settings: &Settings, _record: &Record) -> Result<Vec<String>> {
        let mut plan = Vec::new();
        let is_roots = fs::symlink_metadata(&settings.root).is_ok_and(|found| {
            found.uid() == rustix::process::geteuid().as_raw() && found.mode() & 0o022 == 0
        });
        if !is_roots {
            plan.push(format!("let only root write in {}", settings.root.display()));
        }
        for name in PROGRAMS.iter().filter(|name| !self.is_as_in(&settings.root, name)) {
            plan.push(format!("write {FOLDER}/{name}"));
        }
        if !Self::is_sandbox_armed(&settings.root) {
            plan.push("let Chromium draw its pages apart".to_owned());
        }
        if !settings.root.exists()
            || pack_files(&settings.root.join("catalog"))? != pack_files(&self.0.file(CATALOGUE))?
        {
            plan.push(format!("write {CATALOGUE}"));
        }
        if !self.0.file(DOWNLOADS).is_dir() {
            plan.push(format!("create {DOWNLOADS}"));
        }
        plan.extend(self.0.differing(&commands(settings)?));
        Ok(plan)
    }

    fn apply(&self, settings: &Settings, record: &mut Record, _say: Say) -> Result<()> {
        let root = &settings.root;
        if !root.join(release::VERSION).is_file() {
            bail!("GameCore is not in {}", root.display());
        }
        self.take_program_folder(settings)?;
        // From here on nothing can change between a look and a copy.
        self.arm_the_sandbox(root)?;
        for name in PROGRAMS {
            let source = root.join(release::program(Os::Linux, name));
            refuse_a_place_of_others(&source)?;
            let content = fs::read(&source).with_context(|| source.display().to_string())?;
            write(&self.0.file(FOLDER).join(name), &content, PROGRAM_MODE)?;
        }
        self.copy_catalogue(root)?;
        fs::create_dir_all(self.0.file(DOWNLOADS))?;
        self.0.system.give_to_player(settings, &self.0.file(DOWNLOADS))?;
        if self.0.write_all(self.name(), record, &commands(settings)?)? {
            self.0.must("systemctl", &["daemon-reload"])?;
        }
        Ok(())
    }

    fn undo(&self, record: &Record, _say: Say) -> Result<()> {
        self.0.put_back(self.name(), record)?;
        self.0.must("systemctl", &["daemon-reload"])?;
        // This very program may be in it: Linux keeps it until it ends.
        plan::remove(&self.0.file(FOLDER))?;
        plan::remove(&self.0.file(DOWNLOADS))
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::linux::testing::{install, pc, quiet, settings, settings_with};

    /// A small release, installed.
    pub fn put_release(root: &Path) {
        for name in PROGRAMS {
            write(&root.join("bin").join(name), name.as_bytes(), 0o755).unwrap();
        }
        let nes = br#"{"linux": {"install": {"provider": "pacman", "packages": ["retroarch"]}}}"#;
        write(&root.join("catalog/nes/pack.json"), nes, 0o644).unwrap();
        write(&root.join("catalog/nes/seed/nes.cfg"), b"x", 0o644).unwrap();
        write(&root.join("catalog/_ota/readme"), b"x", 0o644).unwrap();
        write(&root.join("VERSION"), b"v2.0.0\n", 0o644).unwrap();
    }

    // spec 07 R47
    #[test]
    fn what_root_runs_is_a_copy_in_a_folder_of_its_own() {
        let (folder, pc, _) = pc();
        let settings = settings(folder.path());
        put_release(&settings.root);
        let mut record = Record::open(folder.path()).unwrap();
        let step = RootPrograms(pc.clone());
        assert!(install(&step, &settings, &mut record).len() > 8);
        for name in PROGRAMS {
            assert_eq!(fs::read(pc.file(FOLDER).join(name)).unwrap(), name.as_bytes());
        }
        let packs = packs_of(&pc.file(CATALOGUE)).unwrap();
        assert_eq!(packs.len(), 1);
        assert!(!pc.file(CATALOGUE).join("nes/seed").exists());
        // A new version of the shell alone.
        let sandbox = settings.root.join("shell/chrome-sandbox");
        write(&sandbox, b"new", 0o755).unwrap();
        assert_eq!(install(&step, &settings, &mut record).len(), 1);
        assert_eq!(fs::metadata(&sandbox).unwrap().mode() & 0o7777, SANDBOX_MODE);
        // A new version of one program.
        write(&settings.root.join("bin/gamecore-helper"), b"new", 0o755).unwrap();
        assert_eq!(step.plan(&settings, &record).unwrap(), ["write /usr/lib/gamecore/gamecore-helper"]);
        install(&step, &settings, &mut record);
        // One nobody can start is not as it should be, whatever it holds.
        let session = pc.file(SESSION);
        fs::set_permissions(&session, fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(install(&step, &settings, &mut record), ["write /usr/lib/gamecore/gamecore-session"]);
        assert_eq!(fs::metadata(&session).unwrap().mode() & 0o7777, 0o755);
        step.undo(&record, &quiet).unwrap();
        assert!(!pc.file(FOLDER).exists() && !pc.file("/usr/local/bin/gamecore-emu").exists());
    }

    // spec 07 R47
    #[test]
    fn a_program_folder_another_account_writes_gives_root_nothing() {
        let (folder, pc, _) = pc();
        let settings = settings(folder.path());
        put_release(&settings.root);
        fs::set_permissions(settings.root.join("bin"), fs::Permissions::from_mode(0o777)).unwrap();
        let mut record = Record::open(folder.path()).unwrap();
        // The fake `chown` changes nothing.
        let refused = RootPrograms(pc.clone()).apply(&settings, &mut record, &quiet).unwrap_err();
        assert!(refused.to_string().contains("can be replaced"), "{refused}");
        assert!(!pc.file(FOLDER).exists());
    }

    #[test]
    fn with_the_games_in_the_program_folder_only_theirs_are_the_players() {
        let (folder, pc, fake) = pc();
        let settings = settings(folder.path());
        put_release(&settings.root);
        let together = Settings { data: settings.root.clone(), ..settings };
        fs::create_dir(together.root.join("emu")).unwrap();
        let mut record = Record::open(folder.path()).unwrap();
        install(&RootPrograms(pc), &together, &mut record);
        let asked = fake.asked();
        let root = together.root.display();
        assert!(asked.contains(&format!("/usr/bin/chown -h root:root -- {root}")));
        assert!(asked.contains(&format!("give {root}/config")) && together.root.join("config").is_dir());
        assert!(!asked.contains(&format!("give {root}/emu")) && !asked.contains(&format!("give {root}")));
    }

    #[test]
    fn the_commands_know_the_folders_and_who_runs_them() {
        let folder = tempfile::tempdir().unwrap();
        for file in commands(&settings_with(folder.path(), &[])).unwrap() {
            let text = String::from_utf8(file.content).unwrap();
            assert!(!text.contains('@') || text.contains("\"$@\""), "{}: {text}", file.path);
        }
    }
}
