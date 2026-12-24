//! What GameCore's own SDL2 and SDL3 say of the connected pads, kept for a few seconds. Spec 06 §1.10, §1.11.

use std::{
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use platform::{PadInfo, SdlPad, SdlQuestion, SdlVersion};

use crate::{App, foundation::errors::Result};

/// SDL opens every pad, and a Bluetooth one that sleeps takes seconds.
pub const ASK: Duration = Duration::from_secs(8);
/// One pass over the emulators asks the same question about ten times.
const KEEP: Duration = Duration::from_secs(5);
/// A pad that is not in the answer may have come since. Not more often: each question is a program.
const ASK_AGAIN: Duration = Duration::from_secs(1);

/// An SDL that hung is left alone for this long: more than `ASK`, because the other SDL may be asked between
/// two pads, and hang too.
const REST: Duration = Duration::from_secs(10);

/// `None` in the place of the pads: it was not in time.
type Kept = Mutex<Option<(Instant, Option<Vec<SdlPad>>)>>;

#[derive(Default)]
pub struct SdlAnswers {
    sdl2: Kept,
    sdl3: Kept,
}

impl SdlAnswers {
    /// This pad as that SDL sees it. `Ok(None)`: it does not. Blocks for `ASK` at most.
    ///
    /// SDL3 is told the owner's mappings, as the emulators are: it names a pad by them. SDL2 is not: it would
    /// give the owner's capture back as its own knowledge.
    ///
    /// # Errors
    /// SDL could not be asked, which says nothing of the pad. Only a lack of time is remembered, so that one
    /// SDL that hangs does not cost each pad its wait.
    pub fn find(&self, app: &App, version: SdlVersion, pad: &PadInfo) -> Result<Option<SdlPad>> {
        let kept = match version {
            SdlVersion::Sdl2 => &self.sdl2,
            SdlVersion::Sdl3 => &self.sdl3,
        };
        // Held while SDL is asked: a second caller waits for the same answer.
        let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
        match &*kept {
            Some((date, None)) if date.elapsed() < REST => return Err(platform::Error::TimedOut.into()),
            Some((date, Some(pads))) if date.elapsed() < KEEP => {
                let found = same_pad(pads, pad);
                if found.is_some() || date.elapsed() < ASK_AGAIN {
                    return Ok(found);
                }
            }
            _ => {}
        }
        let mappings = match version {
            SdlVersion::Sdl2 => None,
            SdlVersion::Sdl3 => super::mapping_file(app),
        };
        let question = SdlQuestion { version, library: None, mappings, hidapi: None, limit: ASK };
        let answer = app.machine.pad_reader.ask_sdl(&question);
        if answer == Err(platform::Error::TimedOut) {
            *kept = Some((Instant::now(), None));
        }
        let pads = answer?;
        let found = same_pad(&pads, pad);
        // An SDL that saw nothing at all may only have been too early.
        *kept = (!pads.is_empty()).then(|| (Instant::now(), Some(pads)));
        Ok(found)
    }

    /// The owner's mappings changed: SDL3 may give another name.
    pub fn forget(&self) {
        for kept in [&self.sdl2, &self.sdl3] {
            *kept.lock().unwrap_or_else(PoisonError::into_inner) = None;
        }
    }
}

/// The same model, and of two equal ones the one with the same address, else on the same bus: each has a GUID
/// of its own.
pub fn same_pad(pads: &[SdlPad], wanted: &PadInfo) -> Option<SdlPad> {
    let likeness = |pad: &&SdlPad| {
        (
            wanted.address.is_some() && pad.address == wanted.address,
            pad.path == wanted.path,
            pad.guid.get(..2) == wanted.guid.get(..2),
        )
    };
    let same_model = pads.iter().filter(|pad| (pad.vendor, pad.product) == (wanted.vendor, wanted.product));
    // The first of equals, as SDL lists them.
    same_model.rev().max_by_key(likeness).cloned()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::server::testing::TestServer;

    fn sdl_pad(guid: &str, path: &str) -> SdlPad {
        SdlPad { vendor: 0x054c, product: 0x0ce6, guid: guid.into(), path: path.into(), ..SdlPad::default() }
    }

    /// Two pads of one model used to get the answer of the first.
    #[test]
    fn two_pads_of_one_model_have_each_their_own_answer() {
        let server = TestServer::start();
        let bluetooth = server.app.machine.pad_reader.pads().remove(0);
        let cable = PadInfo { address: None, guid: "030000004c050000e60c".into(), ..bluetooth.clone() };
        let seen = [sdl_pad("0300", "/dev/hidraw1"), sdl_pad("0500", "/dev/hidraw2")];
        assert_eq!(same_pad(&seen, &bluetooth).unwrap().guid, "0500");
        assert_eq!(same_pad(&seen, &cable).unwrap().guid, "0300");
        let other = PadInfo { product: 1, ..bluetooth };
        assert_eq!(same_pad(&seen, &other), None);
    }

    // spec 06 R56
    #[test]
    fn an_sdl_that_cannot_be_asked_is_not_an_answer_and_is_not_kept() {
        let server = TestServer::start();
        let app = &server.app;
        let pad = app.machine.pad_reader.pads().remove(0);
        let find = |version| app.controllers.sdl.find(app, version, &pad);
        server.pc().refuse("sdl", true);
        assert!(find(SdlVersion::Sdl2).is_err());
        server.pc().refuse("sdl", false);
        assert!(find(SdlVersion::Sdl2).unwrap().is_some());

        assert_eq!(find(SdlVersion::Sdl3).unwrap(), None);
        let named = json!({"version": "sdl3", "pads": [{"vendor": 0x054c, "product": 0x0ce6, "guid": "05",
            "name": "DualSense", "path": "", "address": null, "axes": 0, "mapping": ""}]});
        server.pc().happen("sdl-answers", &named).unwrap();
        assert_eq!(find(SdlVersion::Sdl3).unwrap().unwrap().name, "DualSense", "an empty list was not kept");
    }

    /// Three pads and an SDL3 that hangs used to take the whole time of a pass, and every name with it.
    #[test]
    fn an_sdl_that_hangs_is_not_asked_again_for_the_next_pad() {
        let server = TestServer::start();
        let app = &server.app;
        let pad = app.machine.pad_reader.pads().remove(0);
        let find = || app.controllers.sdl.find(app, SdlVersion::Sdl2, &pad);
        server.pc().refuse("sdl-in-time", true);
        assert!(find().is_err());
        server.pc().refuse("sdl-in-time", false);
        assert!(find().is_err(), "the answer of a moment ago");
        app.controllers.sdl.forget();
        assert!(find().unwrap().is_some());
    }
}
