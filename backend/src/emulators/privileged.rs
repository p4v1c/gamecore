//! The fields only a pack of the release may have: packages of the system, USB rules, rights of the PC. What
//! needs root is asked of `gamecore-helper` by the id of the pack: it reads the rest in its own catalogue.
//!
//! `sandbox` is given with the Flatpak. What else a pack of a Python edition may name (`postInstall`,
//! `services`, `sources`, `files`, `secrets`) is code of the pack here: `check-packs` refuses it.

use std::sync::Arc;

use platform::{Os, PackRight, PackageSource};

use super::programs::system_packages;
use crate::{
    App,
    foundation::{Error, errors::Result},
    packs::{self, Install, Pack},
};

/// After the program is there and before its settings. `say` shows a line on the TV. An error is shown, and
/// the install goes on: each right is tried, whatever became of the one before.
pub fn apply(app: &App, pack: &Arc<Pack>, say: &mut dyn FnMut(&str)) -> Result<()> {
    let mut wrong = Vec::new();
    if let Some(source) = packages_of(pack)
        && app.machine.packages.is_installed(&source) != Some(true)
        && let Err(error) = app.machine.packages.install(&source, say)
    {
        wrong.push(format!("the packages it needs did not come ({error})"));
    }
    for (pack, right) in rights_of(app, pack) {
        if let Err(error) = app.machine.packages.set_right(pack.id.as_str(), right, true, say) {
            wrong.push(match right {
                PackRight::Usb => format!("its USB accessories may not answer ({error})"),
                PackRight::Host => format!("it did not get its rights on this PC ({error})"),
            });
        }
    }
    all_or(wrong)
}

/// After the program is gone. What a pack of `staying` needs too is kept.
pub fn undo(app: &App, pack: &Arc<Pack>, staying: &[Arc<Pack>], say: &mut dyn FnMut(&str)) -> Result<()> {
    let mut wrong = Vec::new();
    // The helper keeps what was there before us, and what another pack uses.
    if let Some(source) = packages_of(pack)
        && let Err(error) = app.machine.packages.remove(&source, say)
    {
        wrong.push(format!("the packages it brought stay ({error})"));
    }
    let needed: Vec<(Arc<Pack>, PackRight)> =
        staying.iter().filter(|other| other.id != pack.id).flat_map(|other| rights_of(app, other)).collect();
    for (pack, right) in rights_of(app, pack) {
        // One right of the PC serves every pack that asks for it; USB rules are those of one pack.
        let is_needed = needed
            .iter()
            .any(|(other, needed)| *needed == right && (right == PackRight::Host || other.id == pack.id));
        if !is_needed && let Err(error) = app.machine.packages.set_right(pack.id.as_str(), right, false, say)
        {
            wrong.push(format!("a right it had on this PC stays ({error})"));
        }
    }
    all_or(wrong)
}

fn all_or(wrong: Vec<String>) -> Result<()> {
    if wrong.is_empty() { Ok(()) } else { Err(Error::conflict(wrong.join("; "))) }
}

/// The packages beside its program. Those of a program of the system come and go with it.
fn packages_of(pack: &Pack) -> Option<PackageSource> {
    let mut names = pack.packages.as_ref().map(|packages| packages.pacman.clone()).unwrap_or_default();
    match &pack.install {
        Some(Install::GithubArchive { requires, .. }) => names.extend(requires.iter().cloned()),
        Some(Install::Pacman { .. }) => return None,
        _ => {}
    }
    (!names.is_empty()).then(|| system_packages(pack, &names))
}

/// Its own, and those of the pack whose emulator it runs on. Windows has none to give.
fn rights_of(app: &App, pack: &Arc<Pack>) -> Vec<(Arc<Pack>, PackRight)> {
    if app.machine.capabilities.system != Os::Linux {
        return Vec::new();
    }
    let owner = packs::owner(app, &pack.id).filter(|owner| owner.id != pack.id);
    let mut rights = Vec::new();
    for pack in [Some(pack.clone()), owner].into_iter().flatten() {
        if pack.usb.iter().any(|device| device.udev_rule.is_some()) {
            rights.push((pack.clone(), PackRight::Usb));
        }
        if pack.host_access.is_some() {
            rights.push((pack, PackRight::Host));
        }
    }
    rights
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packs::testing::{id, shipped};

    fn asked(pc: &crate::server::testing::TestServer) -> Vec<String> {
        let calls = pc.pc().calls();
        calls.into_iter().filter(|call| call.starts_with("packages: ")).collect()
    }

    // spec 07 R44
    #[test]
    fn the_rights_of_a_pack_are_given_and_taken_back_with_its_last_user() {
        let pc = shipped(Os::Linux);
        let pack = |name: &str| packs::pack(&pc.app, &id(name)).unwrap();
        // Wii has none of its own: they are those of the emulator it runs on.
        apply(&pc.app, &pack("wii"), &mut |_| ()).unwrap();
        assert_eq!(asked(&pc), ["packages: give Usb of gamecube"]);
        undo(&pc.app, &pack("gamecube"), &[pack("wii"), pack("nes")], &mut |_| ()).unwrap();
        assert_eq!(asked(&pc).len(), 1, "Wii still needs it");
        undo(&pc.app, &pack("wii"), &[pack("nes")], &mut |_| ()).unwrap();
        assert_eq!(asked(&pc)[1..], ["packages: take back Usb of gamecube"]);
    }

    #[test]
    fn packages_come_once_and_go_through_the_helper() {
        let pc = shipped(Os::Linux);
        let duckstation = packs::pack(&pc.app, &id("duckstation")).unwrap();
        for _ in 0..2 {
            apply(&pc.app, &duckstation, &mut |_| ()).unwrap();
        }
        undo(&pc.app, &duckstation, &[], &mut |_| ()).unwrap();
        let asked = asked(&pc);
        assert_eq!(asked.len(), 2, "{asked:?}");
        assert!(asked[0].contains("install") && asked[0].contains("fuse2"), "{asked:?}");
        assert!(asked[1].contains("remove") && asked[1].contains("fuse2"), "{asked:?}");
    }

    #[test]
    fn a_refusal_is_told_and_windows_has_nothing_to_give() {
        let pc = shipped(Os::Linux);
        pc.pc().refuse("packages", true);
        let gamecube = packs::pack(&pc.app, &id("gamecube")).unwrap();
        let error = apply(&pc.app, &gamecube, &mut |_| ()).unwrap_err();
        assert!(error.words().contains("USB accessories may not answer"), "{}", error.words());

        let pc = shipped(Os::Windows);
        let gamecube = packs::pack(&pc.app, &id("gamecube")).unwrap();
        apply(&pc.app, &gamecube, &mut |_| ()).unwrap();
        assert!(asked(&pc).is_empty());
    }
}
