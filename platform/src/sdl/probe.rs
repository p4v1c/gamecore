//! What one SDL library says of the pads. Each question is a process of its own (`gamecore probe-sdl`):
//! two SDL cannot live in one program, an emulator's may crash, and one that hangs can be ended.
//! Spec 06 §1.11.

use std::{ffi::c_int, path::Path, process::Command};

use super::{
    library::{Sdl2, Sdl3, text},
    normalize_address,
    reader::PADS,
};
use crate::{Error, PadFacts, Result, SdlPad, SdlQuestion, SdlVersion, command};

/// Where SDL reads a mapping table from. A probe that inherits one gives the owner's capture back as if SDL
/// had said it. spec 06 R57
const MAPPINGS_FILE: &str = "SDL_GAMECONTROLLERCONFIG_FILE";
const MAPPINGS: &str = "SDL_GAMECONTROLLERCONFIG";

pub fn ask(facts: &dyn PadFacts, question: &SdlQuestion) -> Result<Vec<SdlPad>> {
    let library = question.library.clone().unwrap_or_else(|| facts.sdl_library(question.version));
    let mut command = Command::new(std::env::current_exe()?);
    command.arg("probe-sdl").arg(question.version.name()).arg(library);
    set_environment(&mut command, facts, question);
    let answer = command::ask(&mut command, question.limit)?;
    if !answer.is_success() {
        return Err(Error::other(answer.complaint()));
    }
    serde_json::from_str(&answer.stdout).map_err(Error::other)
}

fn set_environment(command: &mut Command, facts: &dyn PadFacts, question: &SdlQuestion) {
    command.env_remove(MAPPINGS_FILE).env_remove(MAPPINGS).envs(facts.sdl_hints().iter().copied());
    if let Some(file) = &question.mappings {
        command.env(MAPPINGS_FILE, file);
    }
    if let Some(is_on) = question.hidapi {
        command.env("SDL_JOYSTICK_HIDAPI", if is_on { "1" } else { "0" });
    }
}

/// Answers in this process, which must end afterwards.
pub fn probe(version: SdlVersion, library: &Path) -> Result<Vec<SdlPad>> {
    match version {
        SdlVersion::Sdl2 => ask_sdl2(library),
        SdlVersion::Sdl3 => ask_sdl3(library),
    }
}

/// Every joystick, in this library's own order.
fn ask_sdl2(library: &Path) -> Result<Vec<SdlPad>> {
    let sdl = Sdl2::open(library)?;
    if (sdl.init)(PADS) != 0 {
        return Err(sdl.fault());
    }
    let pads = (0..(sdl.count)()).map(|index| {
        let mut pad = SdlPad {
            vendor: (sdl.vendor_at)(index),
            product: (sdl.product_at)(index),
            guid: (sdl.guid_at)(index).to_hex(),
            mapping: text((sdl.mapping_at)(index)),
            ..SdlPad::default()
        };
        if let Some(joystick) = (sdl.open_joystick)(index) {
            pad.name = text((sdl.name)(joystick));
            pad.serial = text((sdl.serial)(joystick));
            pad.address = normalize_address(&pad.serial);
            pad.path = sdl.path(joystick);
            pad.axes = u8::try_from((sdl.axes)(joystick)).unwrap_or(0);
        }
        pad
    });
    let pads = pads.collect();
    // SAFETY: nothing of SDL is used afterwards.
    unsafe { (sdl.quit)() };
    Ok(pads)
}

/// Every gamepad, with the name this SDL3 and its emulator show.
fn ask_sdl3(library: &Path) -> Result<Vec<SdlPad>> {
    /// `SDL_INIT_GAMEPAD`.
    const GAMEPADS: u32 = 0x2000;
    let sdl = Sdl3::open(library)?;
    if !(sdl.init)(GAMEPADS) {
        return Err(sdl.fault());
    }
    let mut count: c_int = 0;
    let ids = (sdl.gamepads)(&mut count);
    let mut pads = Vec::new();
    if !ids.is_null() {
        // SAFETY: SDL gives `count` numbers there.
        let listed = unsafe { std::slice::from_raw_parts(ids, usize::try_from(count).unwrap_or(0)) };
        pads.extend(listed.iter().map(|&id| {
            // Only an open pad says it.
            let serial = (sdl.open_gamepad)(id).map(|pad| text((sdl.serial)(pad))).unwrap_or_default();
            SdlPad {
                vendor: (sdl.vendor_of)(id),
                product: (sdl.product_of)(id),
                guid: (sdl.guid_of)(id).to_hex(),
                name: text((sdl.name_of)(id)),
                path: text((sdl.path_of)(id)),
                number: u8::try_from((sdl.number_of)(id)).ok(),
                address: normalize_address(&serial),
                serial,
                ..SdlPad::default()
            }
        }));
        // SAFETY: given by SDL for this, and used no more.
        unsafe { (sdl.free)(ids.cast()) };
    }
    // SAFETY: nothing of SDL is used afterwards.
    unsafe { (sdl.quit)() };
    Ok(pads)
}

#[cfg(test)]
mod tests {
    use std::{ffi::OsStr, path::PathBuf, time::Duration};

    use super::*;
    use crate::{Battery, PadInfo};

    struct Facts;

    impl PadFacts for Facts {
        fn battery_of(&self, _pad: &PadInfo) -> Option<Battery> {
            None
        }
        fn address_of(&self, _pad: &PadInfo) -> Option<String> {
            None
        }
        fn is_ignored(&self, _pad: &PadInfo) -> bool {
            false
        }
        fn sdl_hints(&self) -> &'static [(&'static str, &'static str)] {
            &[("SDL_JOYSTICK_WGI", "0")]
        }
        fn reader_hints(&self) -> &'static [(&'static str, &'static str)] {
            &[]
        }
        fn sdl_library(&self, _version: SdlVersion) -> PathBuf {
            "none".into()
        }
        fn refused_devices(&self) -> Option<(usize, usize)> {
            None
        }
    }

    fn environment(mappings: Option<&str>) -> Vec<(String, Option<String>)> {
        let question = SdlQuestion {
            version: SdlVersion::Sdl2,
            library: None,
            mappings: mappings.map(PathBuf::from),
            hidapi: Some(false),
            limit: Duration::from_secs(1),
        };
        let mut command = Command::new("x");
        command.env(MAPPINGS_FILE, "/inherited").env(MAPPINGS, "inherited");
        set_environment(&mut command, &Facts, &question);
        let text = |value: &OsStr| value.to_string_lossy().into_owned();
        command.get_envs().map(|(name, value)| (text(name), value.map(text))).collect()
    }

    // spec 06 R57, R25
    #[test]
    fn a_probe_is_never_handed_a_mapping_table_and_reads_pads_as_the_games_do() {
        let set = environment(None);
        assert!(set.contains(&(MAPPINGS_FILE.to_owned(), None)));
        assert!(set.contains(&(MAPPINGS.to_owned(), None)));
        assert!(set.contains(&("SDL_JOYSTICK_WGI".to_owned(), Some("0".to_owned()))));
        assert!(set.contains(&("SDL_JOYSTICK_HIDAPI".to_owned(), Some("0".to_owned()))));
        assert!(
            environment(Some("/served")).contains(&(MAPPINGS_FILE.to_owned(), Some("/served".to_owned())))
        );
    }
}
