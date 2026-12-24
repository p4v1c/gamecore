//! Each recognised file where its emulator reads it. What was dropped stays where it is.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs,
    path::{Component, Path, PathBuf},
    sync::Arc,
};

use platform::files;
use serde::{Deserialize, Serialize};

use super::{
    check::{firmware_folder, folder_of, md5_of},
    identify::{Kind, Table, nca_id},
    intake::Found,
};
use crate::{
    App,
    foundation::{errors::Result, text::base_name},
    packs::Pack,
};

/// A Switch firmware has more than 200. A handful is the content of a game.
const MIN_FIRMWARE_PIECES: usize = 30;
/// It holds the saves of the DSiWare games: one that is there is never replaced.
const NEVER_REPLACED: &str = "dsi_nand.bin";

/// The worst comes first: a file with two destinations gets one row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    /// Could not be written or installed. Tried again later.
    Failed,
    /// Another file is there: the player decides.
    Kept,
    /// Written over another file, which was set aside first.
    Replaced,
    Filed,
    /// It was in place.
    Same,
    /// Recognised, and no console here uses it.
    Unneeded,
    /// Its console is not on the grid.
    Waiting,
    Unknown,
}

/// What became of one dropped file. On the TV, and in `bios-folder.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub file: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system_label: Option<String>,
    pub outcome: Outcome,
    #[serde(default)]
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dest: Option<String>,
}

impl Row {
    pub fn new(file: &str, outcome: Outcome, reason: impl Into<String>) -> Self {
        Self {
            file: file.to_owned(),
            label: None,
            system: None,
            system_label: None,
            outcome,
            reason: reason.into(),
            dest: None,
        }
    }
}

struct Placed {
    outcome: Outcome,
    reason: String,
    dest: Option<PathBuf>,
}

impl Placed {
    fn new(outcome: Outcome, reason: impl Into<String>) -> Self {
        Self { outcome, reason: reason.into(), dest: None }
    }

    fn at(self, dest: PathBuf) -> Self {
        Self { dest: Some(dest), ..self }
    }
}

/// How the pack of an emulator installs its firmware: the files by name, and whether they replace the one
/// that is there.
pub type InstallFirmware =
    dyn Fn(&App, &Pack, &BTreeMap<String, PathBuf>, bool) -> Result<(Outcome, String)> + Send + Sync;

/// Told which console's firmware goes in, and what was filed until then.
pub type Tell<'a> = dyn Fn(&str, &BTreeMap<String, String>) -> Result<bool> + 'a;

/// One look at the folder: what it knows, and what it wrote.
pub struct Pass<'a> {
    pub app: &'a App,
    pub packs: &'a BTreeMap<String, Arc<Pack>>,
    pub table: &'a Table,
    /// The ids on the grid.
    pub live: &'a BTreeSet<String>,
    /// Where replaced files go: a folder of this look alone.
    pub set_aside: PathBuf,
    /// The dropped files the player chose.
    pub chosen: BTreeSet<String>,
    /// The hash of what was put at each place, once.
    pub filed: BTreeMap<String, String>,
    pub install: &'a InstallFirmware,
    /// The console whose firmware a power cut interrupted. Cut in the middle, an install looks finished.
    pub interrupted: String,
    /// Told before a firmware goes in, which takes minutes, and with `""` after it. `false`: a game has
    /// started, so stop here.
    pub tell: &'a Tell<'a>,
    pub written: HashMap<PathBuf, String>,
}

impl Pass<'_> {
    /// The pack that reads this system's files, when its console is on the grid. An old tile (ryujinx,
    /// dolphin) counts for the packs that took it over.
    fn pack_for(&self, system: &str) -> Option<&Arc<Pack>> {
        let pack = self.packs.get(system)?;
        let is_successor = |old: &Arc<Pack>| {
            self.live.contains(old.id.as_str()) && old.superseded_by.iter().any(|id| id.as_str() == system)
        };
        (self.live.contains(system) || self.packs.values().any(is_successor)).then_some(pack)
    }

    /// A row per dropped file, or per firmware. `None`: a game has started.
    pub fn place_all(&mut self, found: &[Found]) -> Result<Option<Vec<Row>>> {
        let mut rows = Vec::new();
        let mut firmwares: BTreeMap<String, Vec<&Found>> = BTreeMap::new();
        for item in found.iter().filter(|item| item.hit.kind == Kind::Nca) {
            firmwares.entry(firmware_name(item)).or_default().push(item);
        }
        // What the player chose goes first: the others find its place taken. Firmwares go before files: a
        // game that starts puts this look off, and files already in place would not be announced.
        let mut firmwares: Vec<_> = firmwares.into_iter().collect();
        firmwares.sort_by_key(|(name, _)| !self.chosen.contains(name));
        for (name, pieces) in firmwares {
            let Some(row) = self.place_switch_firmware(&name, &pieces)? else { return Ok(None) };
            rows.push(row);
        }
        let mut items: Vec<&Found> = found.iter().filter(|item| item.hit.kind != Kind::Nca).collect();
        items.sort_by_key(|item| (item.hit.kind != Kind::Pup, !self.chosen.contains(&item.file)));
        for item in items {
            let pack = self.pack_for(&item.hit.system).cloned();
            let (shown, placed) = match (item.hit.kind, pack) {
                (Kind::Unneeded(reason), _) => (None, Placed::new(Outcome::Unneeded, reason)),
                (_, None) => (self.packs.get(&item.hit.system).cloned(), Placed::new(Outcome::Waiting, "")),
                (Kind::Pup, Some(pack)) => {
                    let files = BTreeMap::from([("PS3UPDAT.PUP".to_owned(), item.path.clone())]);
                    let is_chosen = self.chosen.contains(&item.file);
                    let Some(placed) = self.install_firmware(&pack, &files, is_chosen)? else {
                        return Ok(None);
                    };
                    (Some(pack), placed)
                }
                (_, Some(pack)) => {
                    let placed = self.place_file(item, &pack);
                    (Some(pack), placed)
                }
            };
            rows.push(row(&item.file, item, shown.as_deref(), placed));
        }
        Ok(Some(rows))
    }

    fn place_switch_firmware(&mut self, name: &str, pieces: &[&Found]) -> Result<Option<Row>> {
        let Some(first) = pieces.first() else { return Ok(None) };
        let files: BTreeMap<String, PathBuf> =
            pieces.iter().filter_map(|item| Some((nca_id(&item.name)?, item.path.clone()))).collect();
        let pack = self.pack_for("switch").cloned();
        if files.len() < MIN_FIRMWARE_PIECES {
            let reason = format!("{} .nca files: too few for a Switch firmware.", files.len());
            let placed = Placed::new(Outcome::Unknown, reason);
            return Ok(Some(row(name, first, pack.as_deref(), placed)));
        }
        let Some(pack) = pack else {
            let shown = self.packs.get("switch").map(|pack| &**pack);
            return Ok(Some(row(name, first, shown, Placed::new(Outcome::Waiting, ""))));
        };
        let is_chosen = self.chosen.contains(name);
        let placed = self.install_firmware(&pack, &files, is_chosen)?;
        Ok(placed.map(|placed| row(name, first, Some(&pack), placed)))
    }

    fn install_firmware(
        &mut self,
        pack: &Arc<Pack>,
        files: &BTreeMap<String, PathBuf>,
        is_chosen: bool,
    ) -> Result<Option<Placed>> {
        if !(self.tell)(pack.id.as_str(), &self.filed)? {
            return Ok(None);
        }
        let is_redone = self.interrupted == pack.id.as_str();
        let (outcome, reason) =
            (self.install)(self.app, pack, files, is_chosen || is_redone).unwrap_or_else(|error| {
                log::error!("bios folder: the firmware of {}: {}", pack.id, error.words());
                let reason = "The firmware could not be installed. GameCore will try again.";
                (Outcome::Failed, reason.to_owned())
            });
        (self.tell)("", &self.filed)?;
        let folder = firmware_folder(self.app, pack).or_else(|| folder_of(self.app, pack));
        Ok(Some(Placed { outcome, reason, dest: folder }))
    }

    fn place_file(&mut self, item: &Found, pack: &Pack) -> Placed {
        let Some(root) = folder_of(self.app, pack) else {
            return Placed::new(Outcome::Failed, "This console's pack names no folder for it.");
        };
        let names = if item.hit.names.is_empty() {
            vec![self.app.machine.programs.safe_file_name(base_name(&item.name))]
        } else {
            item.hit.names.clone()
        };
        let is_chosen = self.chosen.contains(&item.file);
        let mut worst: Option<Placed> = None;
        for name in names {
            let dest = root.join(&name);
            let placed = match self.refusal(&dest, &name, &root) {
                Some(reason) => Placed::new(Outcome::Failed, reason),
                None => self.write(&item.path, &dest, &name, pack, is_chosen).unwrap_or_else(|error| {
                    log::warn!("bios folder: {} could not be written: {}", dest.display(), error.words());
                    let reason = format!("{} could not be written: {}.", dest.display(), error.words());
                    Placed::new(Outcome::Failed, reason)
                }),
            }
            .at(dest);
            if worst.as_ref().is_none_or(|worst| placed.outcome < worst.outcome) {
                worst = Some(placed);
            }
        }
        let mut placed = worst.unwrap_or_else(|| Placed::new(Outcome::Failed, "It has no name."));
        if !item.hit.note.is_empty() {
            placed.reason = format!("{} {}", placed.reason, item.hit.note).trim_start().to_owned();
        }
        placed
    }

    /// Why nothing may be written there. The pack may come from anybody, and links lead anywhere.
    fn refusal(&self, dest: &Path, name: &str, root: &Path) -> Option<String> {
        let is_plain = Path::new(name).components().all(|part| matches!(part, Component::Normal(_)));
        let folder = real_path(dest.parent().unwrap_or(root));
        let real_root = real_path(root);
        let roots = self.app.paths.roots();
        if !is_plain || !folder.starts_with(&real_root) {
            return Some(format!("{} leads outside {}.", dest.display(), root.display()));
        }
        if ![&roots.data, &roots.home].into_iter().any(|ours| real_root.starts_with(real_path(ours))) {
            return Some(format!("{} is outside the folders GameCore writes in.", root.display()));
        }
        let is_other = files::is_link(dest) || (dest.exists() && !dest.is_file());
        is_other.then(|| format!("{} is a link or a folder.", dest.display()))
    }

    fn write(
        &mut self,
        from: &Path,
        dest: &Path,
        name: &str,
        pack: &Pack,
        is_chosen: bool,
    ) -> Result<Placed> {
        let new = md5_of(from)?;
        if self.written.get(dest).is_some_and(|other| *other != new) {
            let reason = "Another file in the folder already took this place.";
            return Ok(Placed::new(Outcome::Kept, reason));
        }
        let key = dest.display().to_string();
        let mut placed = Placed::new(Outcome::Filed, "");
        if dest.exists() {
            let old = md5_of(dest)?;
            // melonDS writes into its firmware: what was filed once is in place.
            if old == new || self.filed.get(&key) == Some(&new) {
                self.written.insert(dest.to_owned(), new);
                return Ok(Placed::new(Outcome::Same, ""));
            }
            if base_name(name) == NEVER_REPLACED {
                let reason = "The one already in place holds your DSiWare saves and was left alone.";
                return Ok(Placed::new(Outcome::Unneeded, reason));
            }
            let system = pack.id.as_str();
            let is_better = self.table.is_known(&new, system) && !self.table.is_known(&old, system);
            if !is_chosen && !is_better {
                let reason = "A different file is already there and was left alone.";
                return Ok(Placed::new(Outcome::Kept, reason));
            }
            let aside = self.set_aside.join(system).join(name);
            copy(dest, &aside)?;
            let folder = aside.parent().unwrap_or(&self.set_aside).display();
            placed = Placed::new(Outcome::Replaced, format!("The file it replaced is kept in {folder}."));
        }
        copy(from, dest)?;
        self.filed.insert(key, new.clone());
        self.written.insert(dest.to_owned(), new);
        Ok(placed)
    }
}

// ponytail: held in memory whole, 240 MB for the largest; `platform::files` has no writer that takes a
// stream yet.
fn copy(from: &Path, to: &Path) -> Result<()> {
    if let Some(folder) = to.parent() {
        fs::create_dir_all(folder)?;
    }
    Ok(files::write_atomically(to, &fs::read(from)?)?)
}

/// Every link followed, also for a path that is not there yet.
fn real_path(path: &Path) -> PathBuf {
    let real = path.ancestors().find_map(|above| Some((above, above.canonicalize().ok()?)));
    match real {
        Some((above, real)) => real.join(path.strip_prefix(above).unwrap_or(Path::new(""))),
        None => path.to_owned(),
    }
}

fn row(file: &str, item: &Found, pack: Option<&Pack>, placed: Placed) -> Row {
    Row {
        file: file.to_owned(),
        label: Some(item.hit.label.clone()),
        system: Some(item.hit.system.clone()),
        system_label: Some(pack.map(|pack| pack.label.clone()).unwrap_or_default()),
        outcome: placed.outcome,
        reason: placed.reason,
        dest: placed.dest.map(|dest| dest.display().to_string()),
    }
}

/// The archive or the folder the piece came in: one firmware, one row.
fn firmware_name(item: &Found) -> String {
    if item.file.to_lowercase().ends_with(".zip") {
        return item.file.clone();
    }
    let above = |path: &str| path.rsplit_once('/').map(|(folder, _)| folder.to_owned()).unwrap_or_default();
    let mut folder = above(&item.file);
    // `<id>.nca/00`
    if folder.to_lowercase().ends_with(".nca") {
        folder = above(&folder);
    }
    if folder.is_empty() { "Switch firmware files".into() } else { folder }
}

/// The arcade sets the packs ask for, by file name.
pub fn arcade_sets(packs: &BTreeMap<String, Arc<Pack>>) -> HashMap<String, (String, String)> {
    let mut sets = HashMap::new();
    for pack in packs.values().filter(|pack| pack.superseded_by.is_empty()) {
        for wanted in pack.bios.iter().flat_map(|bios| &bios.files) {
            if wanted.file.ends_with(".zip") {
                let set = (pack.id.as_str().to_owned(), wanted.file.clone());
                sets.insert(base_name(&wanted.file).to_lowercase(), set);
            }
        }
    }
    sets
}

#[cfg(test)]
mod tests;
