//! The Rust code of the packs of `catalog/`, compiled into the server. `backend/build.rs` finds it.
//!
//! It goes by the id of the pack, and a pack asks for it: `"strategy": "own"`, `"hooks": true`. One of the
//! owner or of the signed channel that replaces a shipped pack may ask too: it brings data, never code, and
//! this code writes only where the rules of the fields let any pack write.

use super::{hooks::PackHooks, pads::PadCode};

include!(concat!(env!("OUT_DIR"), "/packs.rs"));

pub fn pads(id: &str) -> Option<&'static dyn PadCode> {
    PADS.iter().find(|(pack, _)| *pack == id).map(|(_, code)| *code)
}

pub fn hooks(id: &str) -> Option<&'static dyn PackHooks> {
    HOOKS.iter().find(|(pack, _)| *pack == id).map(|(_, code)| *code)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use platform::Os;

    use super::{
        super::{PadBehaviour, loader::read_pack, testing::catalog},
        *,
    };
    use crate::packs::PackOrigin;

    #[test]
    fn the_code_of_a_folder_is_used_by_its_pack() {
        for entry in fs::read_dir(catalog()).unwrap() {
            let folder = entry.unwrap().path();
            let id = folder.file_name().unwrap().to_string_lossy().into_owned();
            let has = |file: &str| folder.join(file).is_file() && !id.starts_with(['.', '_']);
            assert_eq!(pads(&id).is_some(), has("pads.rs"), "{id}");
            assert_eq!(hooks(&id).is_some(), has("hooks.rs"), "{id}");
            if !has("pack.json") {
                continue;
            }
            // The same file in the owner's folder or in the signed channel keeps the code.
            for (system, origin) in
                [Os::Linux, Os::Windows].into_iter().zip([PackOrigin::Local, PackOrigin::Remote])
            {
                read_pack(&folder, origin, system).unwrap();
            }
            let packs = [Os::Linux, Os::Windows]
                .map(|system| read_pack(&folder, PackOrigin::Shipped, system).unwrap());
            let packs: Vec<_> = packs.into_iter().flatten().map(|found| found.pack).collect();
            let is_own = |pads: &super::super::Controllers| pads.strategy == PadBehaviour::Own;
            let asks_for_pads = packs.iter().any(|pack| pack.controllers.as_ref().is_some_and(is_own));
            assert_eq!(asks_for_pads, has("pads.rs"), "{id}: controllers.strategy");
            assert_eq!(packs.iter().any(|pack| pack.hooks), has("hooks.rs"), "{id}: hooks");
        }
    }
}
