//! The grid after a split: each old tile replaced, where it was, by its successors.

use std::collections::BTreeSet;

use serde_json::Value;

use super::plan::{Packs, Split};
use crate::{foundation::PackId, packs::Pack};

pub fn id_of(row: &Value) -> &str {
    row.get("id").and_then(Value::as_str).unwrap_or_default()
}

fn split_of<'a>(row: &Value, splits: &'a [Split]) -> Option<&'a Split> {
    splits.iter().find(|split| split.old.as_str() == id_of(row))
}

/// The tiles to add, in the order a new PC shows them. `removed`: taken off the grid by the owner.
pub fn missing(grid: &[Value], splits: &[Split], packs: &Packs, removed: &BTreeSet<String>) -> Vec<PackId> {
    let is_on_grid = |id: &PackId| grid.iter().any(|row| id_of(row) == id.as_str());
    let new = splits.iter().flat_map(|split| &split.new).filter_map(|id| packs.get(id));
    let mut new: Vec<&Pack> = new.map(AsRef::as_ref).collect();
    new.sort_by_key(|pack| (pack.order.unwrap_or(u32::MAX), &pack.id));
    let ids = new.into_iter().map(|pack| pack.id.clone());
    ids.filter(|id| !is_on_grid(id) && !removed.contains(id.as_str())).collect()
}

/// The grid while the tiles are added: `packs` adds none whose games an old tile still holds.
pub fn without_old(grid: &[Value], splits: &[Split]) -> Vec<Value> {
    grid.iter().filter(|row| split_of(row, splits).is_none()).cloned().collect()
}

/// `now`, with the replaced tiles of `before` that are not in it, each after the successors it already has.
pub fn with_taken_off(before: Vec<Value>, now: Vec<Value>, packs: &Packs) -> Vec<Value> {
    let is_known = |id: &str| before.iter().any(|row| id_of(row) == id);
    let (mut rest, mut added): (Vec<Value>, Vec<Value>) =
        now.into_iter().partition(|row| is_known(id_of(row)));
    let mut rows = Vec::new();
    for row in &before {
        if let Some(at) = rest.iter().position(|it| id_of(it) == id_of(row)) {
            // The owner may have changed it since.
            rows.push(rest.remove(at));
            continue;
        }
        let old = PackId::parse(id_of(row)).and_then(|id| packs.get(&id));
        let Some(old) = old.filter(|pack| !pack.superseded_by.is_empty()) else { continue };
        let is_new = |it: &mut Value| old.superseded_by.iter().any(|id| id.as_str() == id_of(it));
        rows.extend(added.extract_if(.., is_new));
        rows.push(row.clone());
    }
    rows.extend(rest);
    rows.extend(added);
    rows
}

/// `full`: the grid with its new tiles, at the end. Puts them, and the old tiles that stay, in their place.
pub fn in_place(grid: &[Value], mut full: Vec<Value>, splits: &[Split], added: &[PackId]) -> Vec<Value> {
    let mut take = |id: &str| full.iter().position(|row| id_of(row) == id).map(|at| full.remove(at));
    let mut rows = Vec::new();
    for row in grid {
        let Some(split) = split_of(row, splits) else {
            rows.extend(take(id_of(row)));
            continue;
        };
        rows.extend(added.iter().filter(|id| split.new.contains(id)).filter_map(|id| take(id.as_str())));
        rows.extend(split.keeps_tile().then(|| row.clone()));
    }
    rows.extend(full);
    rows
}

pub fn notes(splits: &[Split], added: &[PackId]) -> Vec<String> {
    let old = |split: &Split| match split.keeps_tile() {
        true => format!("systems.json: {} tile kept, games are left in its folder", split.old),
        false => format!("systems.json: {} tile removed", split.old),
    };
    added.iter().map(|id| format!("systems.json: {id} tile added")).chain(splits.iter().map(old)).collect()
}
