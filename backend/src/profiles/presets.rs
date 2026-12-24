//! Which emulators the shipped settings of a game are for. Spec 04 §1.4, G16.

use std::cmp::Ordering;

use platform::PackageSource;

use crate::{
    App,
    packs::{Install, Pack},
};

/// `None`: nobody knows, and the settings are given all the same.
// ponytail: only Flatpak tells its version here; the receipts of the other installs belong to `emulators`.
pub fn installed_version(app: &App, pack: &Pack) -> Option<String> {
    let Some(Install::Flatpak { app_ids }) = &pack.install else { return None };
    let source = PackageSource::Flatpak { app_ids: app_ids.clone(), overrides: Vec::new() };
    app.machine.packages.version(&source)
}

/// `>=0.0.30, <1`. An unknown version passes: a feature that silently does nothing is worse than an option
/// an old build ignores.
pub fn is_in_range(range: &str, version: Option<&str>) -> bool {
    let have = version.map(numbers).unwrap_or_default();
    have.is_empty() || range.split(',').all(|clause| allows(clause.trim(), &have))
}

fn allows(clause: &str, have: &[u64]) -> bool {
    let wanted = clause.trim_start_matches(['<', '>', '=']);
    let order = compare(have, &numbers(wanted));
    match clause.strip_suffix(wanted) {
        _ if numbers(wanted).is_empty() => true,
        Some(">=") => order.is_ge(),
        Some(">") => order.is_gt(),
        Some("<=") => order.is_le(),
        Some("<") => order.is_lt(),
        _ => true,
    }
}

/// The numbers at the start: `0.0.41-19497-c0598f61` is 0.0.41, and a commit has no order.
fn numbers(version: &str) -> Vec<u64> {
    let version = version.trim();
    let end = version.find(|sign: char| !sign.is_ascii_digit() && sign != '.').unwrap_or(version.len());
    version.get(..end).unwrap_or_default().split('.').map_while(|number| number.parse().ok()).collect()
}

fn compare(left: &[u64], right: &[u64]) -> Ordering {
    let width = left.len().max(right.len());
    let padded = |numbers: &[u64]| {
        let mut numbers = numbers.to_vec();
        numbers.resize(width, 0);
        numbers
    };
    padded(left).cmp(&padded(right))
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 04 R26
    #[test]
    fn versions_are_numbers_and_an_unknown_one_passes() {
        for (range, version, allowed) in [
            (">=0.0.30", "0.0.41-19497-c0598f61", true),
            (">=0.0.30", "0.0.4", false),
            (">=0.0.9", "0.0.10", true),
            (">=1.0", "1", true),
            ("<2", "2.0", false),
            ("<=2", "2.0.1", false),
            (">2", "2.0.1", true),
            (">=1, <2", "1.9", true),
            (">=1, <2", "2.1", false),
            (">=9", "nightly", true),
        ] {
            assert_eq!(is_in_range(range, Some(version)), allowed, "{version} in {range}");
        }
        assert!(is_in_range(">=9", None));
    }
}
