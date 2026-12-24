//! SDL, loaded at run time: the pad reader of the server, and the questions asked to an emulator's own SDL.
//! The same code on both systems. Spec 06 §5.3 to §5.5, §1.11.
//!
//! Not written yet: the reader answers "unavailable".

use std::{
    path::Path,
    sync::{Arc, mpsc::Receiver},
};

use crate::{DeviceId, Error, PadEvent, PadFacts, PadInfo, PadReader, Result};

#[derive(Default)]
pub struct SdlPads;

impl PadReader for SdlPads {
    fn start(&self, _facts: Arc<dyn PadFacts>) -> Result<Receiver<(DeviceId, PadEvent)>> {
        Err(Error::Unavailable)
    }

    fn pads(&self) -> Vec<PadInfo> {
        Vec::new()
    }

    fn load_mappings(&self, _file: &Path) -> Result<()> {
        Err(Error::Unavailable)
    }
}

/// Answers one question with the SDL library at `library`, as JSON. Runs in a process of its own
/// (`gamecore probe-sdl`): a foreign library may crash, and two SDL cannot live together.
pub fn probe(_question: &str, _library: &Path) -> Result<serde_json::Value> {
    Err(Error::Unavailable)
}
