//! What the player reads: before the copy as a plan, after it as an account.

use super::{ASIDE, Order, plan::Plan};
use crate::foundation::text;

/// A folder of an addon alone is thousands of files.
const SHOWN: usize = 10;

pub fn text(order: &Order, plan: &Plan, notes: &[String]) -> String {
    let aside: usize = plan.aside.values().map(Vec::len).sum();
    let mut lines = vec![format!("GameCore import: {} -> {}", order.source.display(), order.dest.display())];
    if !order.is_apply {
        lines.push("Plan only: nothing was written. Run again with --apply to copy.".to_owned());
    }
    lines.push(format!(
        "{}: {} file(s) to their place, {aside} to {ASIDE}, {} in all.",
        if order.is_apply { "Copied" } else { "Would copy" },
        plan.copies.len() - aside,
        text::size_text(plan.bytes)
    ));
    let mut section = |title: &str, rows: Vec<String>| {
        if !rows.is_empty() {
            lines.push(format!("\n{title}:"));
            lines.extend(rows.into_iter().map(|row| format!("  {row}")));
        }
    };
    let mut grouped = Vec::new();
    for (why, names) in &plan.aside {
        grouped.push(format!("{why} ({} file(s)):", names.len()));
        grouped.extend(names.iter().take(SHOWN).map(|name| format!("  {name}")));
        if names.len() > SHOWN {
            grouped.push(format!("  and {} more", names.len() - SHOWN));
        }
    }
    section(&format!("Kept aside in {ASIDE}, not used"), grouped);
    section(
        "Renamed, this system refuses the name. A game renamed loses its hours and its place among the favourites",
        plan.renamed.iter().map(|(from, to)| format!("{from} -> {to}")).collect(),
    );
    section("Links, not followed (copy what they lead to by hand if it matters)", plan.links.clone());
    section("Unreadable, left out", plan.unreadable.clone());
    section("After the copy", notes.to_vec());
    lines.push(String::new());
    lines.join("\n")
}
