//! The fields only a pack of the release may have: system packages, sources, rights, secrets. What needs root
//! is asked of `gamecore-helper` by the id of the pack.

use crate::{App, foundation::errors::Result, packs::Pack};

/// After the program is there and before its settings. `say` shows a line on the TV. An error is shown, and
/// the install goes on.
pub fn apply(_app: &App, pack: &Pack, say: &mut dyn FnMut(&str)) -> Result<()> {
    for step in not_applied(pack) {
        say(&format!("{step}: this version of GameCore does not apply it"));
    }
    Ok(())
}

/// Steps the packs of the Python editions may name, and that no code answers to yet.
fn not_applied(pack: &Pack) -> Vec<&'static str> {
    [
        ("postInstall", !pack.post_install.is_empty()),
        ("services", !pack.services.is_empty()),
        ("sources", !pack.sources.is_empty()),
        ("files", !pack.files.is_empty()),
        ("packages", pack.packages.is_some()),
        ("hostAccess", pack.host_access.is_some()),
    ]
    .into_iter()
    .filter_map(|(name, is_there)| is_there.then_some(name))
    .collect()
}
