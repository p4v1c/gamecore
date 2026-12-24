//! The grid after a split: each old tile replaced, where it was, by its successors.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::plan::{Packs, Split};
use crate::packs::Pack;

/// Gives the rows and one line for each change. `removed`: taken off the grid by the owner.
pub fn replace(
    grid: &[Value],
    splits: &[Split],
    packs: &Packs,
    removed: &BTreeSet<String>,
) -> (Vec<Value>, Vec<String>) {
    let id_of = |row: &Value| row.get("id").and_then(Value::as_str).unwrap_or_default().to_owned();
    let on_grid: BTreeSet<String> = grid.iter().map(id_of).collect();
    let (mut rows, mut said) = (Vec::new(), Vec::new());
    for row in grid {
        let id = id_of(row);
        let Some(split) = splits.iter().find(|split| split.old.as_str() == id) else {
            rows.push(row.clone());
            continue;
        };
        let mut new: Vec<&Pack> =
            split.new.iter().filter_map(|id| packs.get(id)).map(AsRef::as_ref).collect();
        new.sort_by(|a, b| (order(a), &a.id).cmp(&(order(b), &b.id)));
        for pack in new {
            if !on_grid.contains(pack.id.as_str()) && !removed.contains(pack.id.as_str()) {
                rows.push(first_row(pack));
                said.push(format!("systems.json: {} tile added", pack.id));
            }
        }
        if split.keeps_tile() {
            rows.push(row.clone());
            said.push(format!("systems.json: {id} tile kept, games are left in its folder"));
        } else {
            said.push(format!("systems.json: {id} tile removed"));
        }
    }
    (rows, said)
}

fn order(pack: &Pack) -> u32 {
    pack.order.unwrap_or(u32::MAX)
}

/// What makes it a tile of this pack. `packs::merge_grid` gives it its program and the rest, as it does for
/// a tile written by an older version, now or at the next start.
fn first_row(pack: &Pack) -> Value {
    json!({
        "id": pack.id,
        "type": "emulator",
        "label": pack.label,
        "platform": pack.platform,
        "color": pack.color,
        "iconPath": format!("assets/logos/{}.png", pack.id),
        "path": "",
        "args": "",
        "romsPath": format!("{}/", super::plan::written_folder(pack)),
        "extensions": pack.roms.as_ref().map(|roms| roms.extensions.clone()).unwrap_or_default(),
    })
}
