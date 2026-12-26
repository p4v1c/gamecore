//! Bringing `systems.json` or `apps.json` in step with the packs, and keeping what the owner changed.
//! Spec 07 §1.4. Nothing is read or written here.

use std::collections::{BTreeMap, BTreeSet};

use platform::{Os, flatpak_app, split_words};
use serde_json::{Map, Value, json};

use super::{Install, LaunchKind, Pack, PackKind, PackLaunch, Tile, loader::Catalogue, tile::retroarch};
use crate::foundation::PackId;

const APP_ID: &str = "@APPID@";
/// The script that started RetroArch until the server did it itself.
const FORMER_RETROARCH: &str = "gamecore-retroarch-launch.py";

/// Which packs without a tile get one.
pub(super) enum Newcomers<'a> {
    /// Those whose program is on this PC.
    Present(&'a dyn Fn(&Pack) -> bool),
    Asked(&'a [PackId]),
    Nobody,
}

/// What a merge asks of the PC.
pub(super) struct Merge<'a> {
    pub packs: &'a Catalogue,
    /// Which of the two files this is.
    pub kind: PackKind,
    pub system: Os,
    /// Taken off the grid by the owner.
    pub removed: &'a BTreeSet<String>,
    pub newcomers: &'a Newcomers<'a>,
    /// Replaces the tokens of a launcher.
    pub expand: &'a dyn Fn(&str) -> String,
    /// Whether this launcher, tokens and all, would start something.
    pub is_there: &'a dyn Fn(&str) -> bool,
}

/// What a merge gave.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Merged {
    pub rows: Vec<Value>,
    /// One sentence for each change, and for each tile that was not added.
    pub notes: Vec<String>,
    pub is_changed: bool,
}

impl Merge<'_> {
    pub fn run(&self, rows: &[Value]) -> Merged {
        let mut merged = Merged::default();
        for row in rows {
            let mut row = row.clone();
            let id = row.get("id").and_then(Value::as_str).unwrap_or_default().to_owned();
            let pack = self.pack(&id);
            if let Some(fields) = row.as_object_mut() {
                let changes = match pack {
                    Some(pack) if pack.kind == self.kind => self.update(fields, pack),
                    // The same id in the other file is another tile.
                    Some(_) => Vec::new(),
                    None => self.free_of_the_script(fields).into_iter().collect(),
                };
                merged.is_changed |= !changes.is_empty();
                merged.notes.extend(changes.into_iter().map(|change| format!("{id}: {change}")));
            }
            merged.rows.push(row);
        }
        self.add_newcomers(&mut merged);
        merged
    }

    fn pack(&self, id: &str) -> Option<&Pack> {
        self.packs.get(&PackId::parse(id)?).map(|found| found.pack.as_ref())
    }

    fn update(&self, row: &mut Map<String, Value>, pack: &Pack) -> Vec<String> {
        let mut changes = Vec::new();
        let text =
            |row: &Map<String, Value>, key| row.get(key).and_then(Value::as_str).unwrap_or("").to_owned();
        if pack.ports_only && row.get("portsOnly") != Some(&Value::Bool(true)) {
            let former = format!("{} {}", text(row, "path"), text(row, "args"));
            for gone in ["scanDirs", "consoles", "fullscreen", "gamepadTrigger", "usb"] {
                row.remove(gone);
            }
            row.extend(
                [
                    ("path", json!("")),
                    ("args", json!("")),
                    ("extensions", json!([])),
                    ("portsOnly", json!(true)),
                ]
                .map(|(key, value)| (key.to_owned(), value)),
            );
            changes.push(format!(
                "runs native ports only, and no longer starts {:?}. The games and the saves of that emulator stay on the disk",
                former.trim()
            ));
        }
        let present = (text(row, "path"), text(row, "args"));
        let own = launcher_on(pack, self.system, self.is_there);
        if present != own
            && let Some(why) = self.why_stale(&present, &own, pack)
        {
            let (path, args) = self.without_the_script(&present.1, pack).unwrap_or(own);
            row.insert("path".to_owned(), path.into());
            row.insert("args".to_owned(), args.into());
            changes.push(format!("launcher updated — {why}"));
        }

        let tile = Tile::of_pack(pack, Default::default());
        let missing = missing_from(row.get("extensions"), tile.extensions.as_deref().unwrap_or_default());
        if !missing.is_empty() {
            extend(row.entry("extensions").or_insert_with(|| json!([])), &missing);
            changes.push(format!("extensions gained {}", missing.join(", ")));
        }
        // An empty list is of an older file. It is not a choice.
        if let Some(systems) = tile.libretro_systems.filter(|systems| !systems.is_empty())
            && is_empty(row.get("libretroSystems"))
        {
            row.insert("libretroSystems".to_owned(), json!(systems));
            changes.push("libretro systems filled in".to_owned());
        }
        if let Some(consoles) = &tile.consoles {
            if is_empty(row.get("consoles")) {
                row.insert("consoles".to_owned(), json!(consoles));
                let ids: Vec<&str> = consoles.iter().map(|console| console.id.as_str()).collect();
                changes.push(format!("consoles filled in ({})", ids.join(", ")));
            } else {
                let mut gained = Vec::new();
                for row in row.get_mut("consoles").and_then(Value::as_array_mut).into_iter().flatten() {
                    let known = consoles
                        .iter()
                        .find(|console| row.get("id").and_then(Value::as_str) == Some(console.id.as_str()));
                    if let (Some(ratio), Some(fields)) =
                        (known.and_then(|known| known.ratio.as_ref()), row.as_object_mut())
                        && !fields.contains_key("ratio")
                    {
                        fields.insert("ratio".to_owned(), json!(ratio));
                        gained.push(known.map_or("", |known| &known.id));
                    }
                }
                if !gained.is_empty() {
                    changes.push(format!("console ratio filled in ({})", gained.join(", ")));
                }
            }
        }
        if let Some(fullscreen) = &tile.fullscreen {
            match row.get_mut("fullscreen") {
                None => {
                    row.insert("fullscreen".to_owned(), json!(fullscreen));
                    changes.push("fullscreen filled in".to_owned());
                }
                // Emptied by the owner: it stays so.
                Some(block) if is_empty(block.get("wm_class")) => {}
                Some(block) => {
                    let mut gained = Vec::new();
                    for (key, wanted) in [("wm_class", &fullscreen.wm_class), ("ignore", &fullscreen.ignore)]
                    {
                        let missing = missing_from(block.get(key), wanted);
                        if let (false, Some(block)) = (missing.is_empty(), block.as_object_mut()) {
                            extend(block.entry(key).or_insert_with(|| json!([])), &missing);
                        }
                        gained.extend(missing);
                    }
                    if !gained.is_empty() {
                        changes.push(format!("fullscreen classes gained {}", gained.join(", ")));
                    }
                }
            }
        }
        changes
    }

    /// A tile without a pack is the owner's, and is not ours to touch. But the Python editions had consoles
    /// that have no pack here, and what started them is no more.
    fn free_of_the_script(&self, row: &mut Map<String, Value>) -> Option<String> {
        let args = retroarch_line(row.get("args")?.as_str()?)?;
        row.insert("path".to_owned(), retroarch(self.system).into());
        row.insert("args".to_owned(), args.into());
        Some(format!("launcher updated — {}", script_is_gone()))
    }

    /// Whether an older version wrote these arguments.
    fn is_former(&self, args: &str, launch: &PackLaunch) -> bool {
        let expanded = (self.expand)(args);
        launch.former_args.iter().any(|former| former == args || (self.expand)(former) == expanded)
    }

    /// The owner's own line of the former script, as RetroArch takes it: his settings, his core and what he
    /// added stay. The saves of one core are not read by another. `None`: the pack's launcher says the same.
    fn without_the_script(&self, args: &str, pack: &Pack) -> Option<(String, String)> {
        let launch = pack.launch.as_ref()?;
        if launch.kind != LaunchKind::Retroarch || self.is_former(args, launch) {
            return None;
        }
        let kept = retroarch_line(args)?;
        let (retroarch, own) = pack.launcher(self.system);
        let words = |line: &str| split_words(&(self.expand)(line), self.system == Os::Linux);
        (words(&kept) != words(&own)).then_some((retroarch, kept))
    }

    /// Why a launcher must be replaced. One that merely differs is the owner's.
    fn why_stale(
        &self,
        (path, args): &(String, String),
        own: &(String, String),
        pack: &Pack,
    ) -> Option<String> {
        let launch = pack.launch.as_ref()?;
        if self.is_former(args, launch) {
            return Some(format!("carries {args:?}, which an older version wrote"));
        }
        if launch.kind == LaunchKind::Retroarch && args.contains(FORMER_RETROARCH) {
            return Some(script_is_gone());
        }
        if self.system == Os::Linux && path == "flatpak" {
            let words: Vec<&str> = args.split_whitespace().collect();
            let app = flatpak_app(&words).filter(|app| *app != APP_ID)?;
            if !self.packs.values().any(|found| app_ids(&found.pack).iter().any(|id| id == app)) {
                return Some(format!("launches {app}, which no pack declares"));
            }
            // It would not follow the pack to another application the day this one disappears.
            return own
                .1
                .contains(APP_ID)
                .then(|| format!("names {app}, which the pack now finds at the launch"));
        }
        // The pack's own program missing means "not installed", which is the launch's to say.
        (*path != own.0 && !(self.is_there)(path)).then(|| format!("{path:?} does not exist on this PC"))
    }

    fn add_newcomers(&self, merged: &mut Merged) {
        let on_grid: BTreeSet<String> = merged
            .rows
            .iter()
            .filter_map(|row| row.get("id").and_then(Value::as_str))
            .map(str::to_owned)
            .collect();
        // The tile of an old pack still holds the games: its successors come when these are moved.
        let mut held = BTreeMap::new();
        let mut declined = self.removed.clone();
        for (id, found) in self.packs {
            for successor in &found.pack.superseded_by {
                if on_grid.contains(id.as_str()) {
                    held.insert(successor, id);
                }
                if self.removed.contains(id.as_str()) {
                    declined.insert(successor.to_string());
                }
            }
        }
        for pack in in_order(self.packs) {
            let id = pack.id.as_str();
            let is_out = pack.kind != self.kind || on_grid.contains(id) || !pack.superseded_by.is_empty();
            let is_wanted = match self.newcomers {
                Newcomers::Asked(asked) => asked.contains(&pack.id),
                Newcomers::Present(_) => !declined.contains(id),
                Newcomers::Nobody => false,
            };
            if is_out || !is_wanted {
                continue;
            }
            if let Some(old) = held.get(&pack.id) {
                let note = format!(
                    "{id}: not added — the {old} tile still holds its games (gamecore split-systems moves them)"
                );
                merged.notes.push(note);
                continue;
            }
            if let Newcomers::Present(is_present) = self.newcomers
                && !is_present(pack)
            {
                merged.notes.push(format!("{id}: not added — its emulator is not installed"));
                continue;
            }
            merged.rows.push(json!(Tile::of_pack(pack, launcher_on(pack, self.system, self.is_there))));
            merged.notes.push(format!("{id}: added"));
            merged.is_changed = true;
        }
    }
}

/// The arguments of RetroArch in a line of the former script. `None`: another line, or one without a core,
/// which started nothing.
fn retroarch_line(args: &str) -> Option<String> {
    let (_, after) = args.split_once(FORMER_RETROARCH)?;
    let after = after.trim_start_matches(['"', '\'']).trim_end();
    let after = after.strip_suffix(" --").unwrap_or(after);
    let (before, core) = after.split_once(" --core")?;
    Some(format!("{before} --libretro{core} --fullscreen").trim().to_owned())
}

fn script_is_gone() -> String {
    format!("starts by {FORMER_RETROARCH}, which is no more")
}

/// The launcher of the pack on this PC: its native program, when that is here.
pub(super) fn launcher_on(pack: &Pack, system: Os, is_there: &dyn Fn(&str) -> bool) -> (String, String) {
    match pack.launch.as_ref().and_then(|launch| launch.prefer_if_present.as_ref()) {
        Some(native) if is_there(&native.path) => (native.path.clone(), native.args.clone()),
        _ => pack.launcher(system),
    }
}

/// As the grid shows them: by `order`, then by id. Without one: last.
pub(super) fn in_order(packs: &Catalogue) -> Vec<&Pack> {
    let mut packs: Vec<&Pack> = packs.values().map(|found| found.pack.as_ref()).collect();
    packs.sort_by_key(|pack| pack.order.unwrap_or(u32::MAX));
    packs
}

/// The Flatpak ids of a pack, in its order of preference. Empty for any other program.
pub(super) fn app_ids(pack: &Pack) -> &[String] {
    match &pack.install {
        Some(Install::Flatpak { app_ids }) => app_ids,
        _ => &[],
    }
}

fn is_empty(list: Option<&Value>) -> bool {
    list.and_then(Value::as_array).is_none_or(Vec::is_empty)
}

fn missing_from(list: Option<&Value>, wanted: &[String]) -> Vec<String> {
    let has =
        |word: &&String| list.and_then(Value::as_array).is_some_and(|list| list.iter().any(|it| it == *word));
    wanted.iter().filter(|word| !has(word)).cloned().collect()
}

fn extend(list: &mut Value, words: &[String]) {
    if let Some(list) = list.as_array_mut() {
        list.extend(words.iter().map(|word| json!(word)));
    }
}

#[cfg(test)]
mod tests;
