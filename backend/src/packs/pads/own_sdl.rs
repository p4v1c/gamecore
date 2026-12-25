//! What the emulator's own SDL says of the pads. Two libraries, or two drivers of one, number the same pad
//! otherwise: the answer of another one is never given instead.

use std::{
    cell::{Cell, OnceCell, RefCell},
    path::PathBuf,
    rc::Rc,
    time::Duration,
};

use platform::{Joystick, Launcher, SdlPad, SdlQuestion, SdlVersion};

use super::super::{LaunchPlan, Pack, launcher_here, merge::app_ids, places};
use crate::{
    App,
    controllers::{
        self, ConnectedPad,
        inputs::{PadInputs, inputs_of, inputs_seen, plain_inputs_of},
    },
    foundation::{Error, errors::Result},
};

type Lists = Vec<(SdlVersion, Rc<Vec<SdlPad>>)>;

/// The SDL of one emulator. An answer is kept, so that asking twice costs once.
struct OwnSdl<'a> {
    app: &'a App,
    launcher: Option<Launcher>,
    limit: Duration,
    lists: RefCell<Lists>,
    /// It was asked, and the emulator is not on this PC.
    is_absent: Cell<bool>,
}

impl<'a> OwnSdl<'a> {
    fn new(app: &'a App, launcher: Option<Launcher>, limit: Duration) -> Self {
        Self { app, launcher, limit, lists: RefCell::default(), is_absent: Cell::new(false) }
    }

    fn launcher(&self) -> Result<&Launcher> {
        self.launcher.as_ref().ok_or_else(|| {
            self.is_absent.set(true);
            Error::conflict("the emulator is not installed")
        })
    }

    fn library(&self, version: SdlVersion) -> Result<PathBuf> {
        let library = self.app.machine.programs.sdl_library(self.launcher()?, version)?;
        library.ok_or_else(|| Error::conflict(format!("the emulator has no {}", version.name())))
    }

    /// Every pad, in the order of that SDL, by what it knows itself: no mapping of the owner's in it.
    fn list(&self, version: SdlVersion) -> Result<Rc<Vec<SdlPad>>> {
        if let Some((_, pads)) = self.lists.borrow().iter().find(|(known, _)| *known == version) {
            return Ok(pads.clone());
        }
        let library = Some(self.library(version)?);
        let question = SdlQuestion { version, library, mappings: None, hidapi: None, limit: self.limit };
        let pads = Rc::new(self.app.machine.pad_reader.ask_sdl(&question)?);
        self.lists.borrow_mut().push((version, pads.clone()));
        Ok(pads)
    }
}

/// A player's pad, for the emulator it is set up in. An error of the questions is not an answer: it goes back
/// with `?`, and the pad is tried again.
pub struct Pad<'a> {
    pub player: u8,
    /// Its `sdl_name` is SDL3's, `None` when nobody knows it, and `twin` its place among those of that name.
    pub pad: &'a ConnectedPad,
    sdl: OwnSdl<'a>,
    inputs: OnceCell<Option<PadInputs>>,
    has_mapping: OnceCell<bool>,
}

#[cfg_attr(not(test), allow(dead_code, reason = "until the first pack that asks for it"))]
impl<'a> Pad<'a> {
    pub(super) fn new(app: &'a App, pack: &Pack, player: u8, pad: &'a ConnectedPad) -> Self {
        let (path, args) = launcher_here(app, pack);
        let launcher = app.machine.programs.launcher(&path, &args, &places(app, app_ids(pack))).ok();
        let sdl = OwnSdl::new(app, launcher, controllers::ASK);
        Self { player, pad, sdl, inputs: OnceCell::new(), has_mapping: OnceCell::new() }
    }

    pub(super) fn is_for_nobody(&self) -> bool {
        self.sdl.is_absent.get()
    }

    /// Whether SDL has a mapping for it. For the emulators that take SDL's names of the buttons.
    pub fn has_mapping(&self) -> Result<bool> {
        if let Some(known) = self.has_mapping.get() {
            return Ok(*known);
        }
        let has_mapping = controllers::has_mapping(self.sdl.app, self.pad)?;
        Ok(*self.has_mapping.get_or_init(|| has_mapping))
    }

    /// The numbers of its buttons, and its GUID, by the emulator's own SDL2. `None`: nobody knows them, and
    /// nothing may be written.
    pub fn inputs(&self) -> Result<Option<&PadInputs>> {
        if let Some(known) = self.inputs.get() {
            return Ok(known.as_ref());
        }
        let library = self.sdl.library(SdlVersion::Sdl2)?;
        let inputs = inputs_of(self.sdl.app, self.pad, Some(&library), self.sdl.limit)?;
        Ok(self.inputs.get_or_init(|| inputs).as_ref())
    }

    /// The numbers of its buttons without any SDL, for an emulator that asks Windows itself.
    pub fn plain_inputs(&self) -> Result<Option<PadInputs>> {
        self.sdl.launcher()?;
        plain_inputs_of(self.sdl.app, &self.pad.device)
    }

    /// This pad by GameCore's own SDL2, for an emulator that has SDL inside its program and no library to ask.
    pub fn seen_by_gamecore(&self) -> Result<Option<SdlPad>> {
        self.sdl.launcher()?;
        self.sdl.app.controllers.sdl.find(self.sdl.app, SdlVersion::Sdl2, &self.pad.device)
    }

    /// Every pad, in the order of the emulator's own SDL.
    pub fn list(&self, version: SdlVersion) -> Result<Rc<Vec<SdlPad>>> {
        self.sdl.list(version)
    }

    /// This pad in that list: GUID, name, path, address, number of axes. `None`: that SDL does not see it.
    pub fn seen_by(&self, version: SdlVersion) -> Result<Option<SdlPad>> {
        Ok(controllers::same_pad(&self.list(version)?, &self.pad.device))
    }
}

/// A game about to start, for the numbers of the pads.
pub struct Launch<'a> {
    pub plan: &'a LaunchPlan,
    pub pads: &'a [ConnectedPad],
    sdl: OwnSdl<'a>,
    joysticks: OnceCell<Vec<Joystick>>,
}

impl<'a> Launch<'a> {
    pub(super) fn new(app: &'a App, plan: &'a LaunchPlan, pads: &'a [ConnectedPad], limit: Duration) -> Self {
        let args = plan.args.iter().map(|word| word.to_string_lossy().into_owned()).collect();
        let launcher = Launcher { program: plan.program.clone(), args };
        Self { plan, pads, sdl: OwnSdl::new(app, Some(launcher), limit), joysticks: OnceCell::new() }
    }

    /// Every pad, in the order of the emulator's own SDL. `None`: it could not be asked, which is in the log.
    pub fn list(&self, version: SdlVersion) -> Option<Rc<Vec<SdlPad>>> {
        let pads = self.sdl.list(version);
        pads.inspect_err(|error| {
            log::warn!("{} did not list the pads: {}", self.plan.program.display(), error.words());
        })
        .ok()
    }

    /// The pads as Windows numbers them for a program without SDL. Empty when it cannot be asked, which is in
    /// the log.
    pub fn joysticks(&self) -> &[Joystick] {
        self.joysticks.get_or_init(|| {
            let joysticks = self.sdl.app.machine.pad_facts.joysticks(self.sdl.limit);
            joysticks
                .inspect_err(|error| log::warn!("the joysticks could not be listed: {error}"))
                .unwrap_or_default()
        })
    }

    /// As `Pad::plain_inputs`.
    pub fn plain_inputs(&self, pad: &ConnectedPad) -> Result<Option<PadInputs>> {
        plain_inputs_of(self.sdl.app, &pad.device)
    }

    /// The numbers of the buttons of one pad, as `Pad::inputs`. Every pad is found in the one list: a question
    /// for each would not fit in the time of a launch.
    pub fn inputs(&self, pad: &ConnectedPad) -> Result<Option<PadInputs>> {
        let library = self.sdl.library(SdlVersion::Sdl2)?;
        let Some(seen) = controllers::same_pad(&self.sdl.list(SdlVersion::Sdl2)?, &pad.device) else {
            return Ok(None);
        };
        inputs_seen(self.sdl.app, pad, Some(&library), self.sdl.limit, &seen)
    }

    /// The mapping the owner once made by hand for that model, as `PadCode::restore` gets it.
    pub fn kept(&self, pad: &ConnectedPad) -> Result<Option<String>> {
        let id = self.plan.pack.as_ref().map(|pack| &pack.id);
        controllers::kept_mapping(self.sdl.app, id, pad)
    }
}
