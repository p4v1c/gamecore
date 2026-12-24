//! The mapping wizard: the owner presses each control of a pad SDL does not know. Spec 06 §1.8.
//!
//! The page keeps the step on screen: skipping, going back and doing again are its business, and it sends the
//! bindings it ended with. One session at a time; it ends when it is saved, cancelled, replaced, or too old.

use std::{
    collections::{BTreeMap, HashMap},
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use platform::{DeviceId, Os, PadEvent, PadInfo, RawInput, SdlVersion};
use serde::Serialize;
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use super::{
    inputs::Input,
    mapping_line::{platform_name, without_checksum},
    names, roster,
};
use crate::{App, foundation::errors::Result};

/// Enough for the slowest walk through 21 controls. Nobody closes the page of an abandoned one.
const LIFE: Duration = Duration::from_secs(600);
/// Of the way from rest to the end. Two limits, so that an axis held at one does not press again and again.
const PRESSED: f32 = 0.6;
const RELEASED: f32 = 0.3;
/// An axis that rests this far out is a trigger with an axis of its own.
const RESTS_AT_AN_END: u16 = i16::MAX as u16 / 2;
/// Of a pad that says none, and whose owner gives none: a line without a name is no line.
const NO_NAME: &str = "Controller";
/// Presses a slow page may be behind.
const PLACES: usize = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum StepKind {
    Button,
    Axis,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Step {
    pub field: &'static str,
    pub kind: StepKind,
    pub label: &'static str,
    /// A pad without it is complete.
    #[serde(skip)]
    pub is_optional: bool,
}

const fn button(field: &'static str, label: &'static str) -> Step {
    Step { field, kind: StepKind::Button, label, is_optional: false }
}

const fn axis(field: &'static str, label: &'static str) -> Step {
    Step { field, kind: StepKind::Axis, label, is_optional: false }
}

const fn optional(step: Step) -> Step {
    Step { is_optional: true, ..step }
}

/// In the order they are asked for: what every pad has comes first, so that a walk left halfway is of use.
pub const STEPS: [Step; 21] = [
    button("a", "A / Cross — the confirm button"),
    button("b", "B / Circle — the back button"),
    button("x", "X / Square"),
    button("y", "Y / Triangle"),
    button("dpup", "D-pad up"),
    button("dpdown", "D-pad down"),
    button("dpleft", "D-pad left"),
    button("dpright", "D-pad right"),
    button("leftshoulder", "Left shoulder (L1 / LB)"),
    button("rightshoulder", "Right shoulder (R1 / RB)"),
    optional(axis("lefttrigger", "Left trigger (L2 / LT)")),
    optional(axis("righttrigger", "Right trigger (R2 / RT)")),
    button("back", "Select / Share / View"),
    button("start", "Start / Options / Menu"),
    optional(button("guide", "The big centre button (PS / Xbox / Home)")),
    optional(button("leftstick", "Press the LEFT stick down (L3)")),
    optional(button("rightstick", "Press the RIGHT stick down (R3)")),
    axis("leftx", "Left stick — push RIGHT"),
    axis("lefty", "Left stick — push DOWN"),
    optional(axis("rightx", "Right stick — push RIGHT")),
    optional(axis("righty", "Right stick — push DOWN")),
];

/// One pad being mapped.
#[derive(Debug, Clone)]
pub struct Session {
    pub id: String,
    pub pad: PadInfo,
    /// The name the page shows, and the one in the file unless the owner gives another.
    pub name: String,
    /// What the emulators call this pad: one line is filed under each.
    pub guids: Vec<String>,
    pub end: Instant,
    /// Cancelled as soon as this session is not the present one: its stream must not go on reading the pad.
    pub is_over: CancellationToken,
}

/// The present session, and what the pads say to it.
pub struct Capture {
    session: Mutex<Option<Session>>,
    heard: broadcast::Sender<(DeviceId, PadEvent)>,
}

impl Default for Capture {
    fn default() -> Self {
        Self { session: Mutex::default(), heard: broadcast::channel(PLACES).0 }
    }
}

impl Capture {
    pub fn hear(&self, device: &DeviceId, event: &PadEvent) {
        // An error: no page listens, which is nearly always.
        if self.heard.receiver_count() > 0 {
            let _ = self.heard.send((device.clone(), *event));
        }
    }

    pub fn listen(&self) -> broadcast::Receiver<(DeviceId, PadEvent)> {
        self.heard.subscribe()
    }

    pub fn present(&self) -> Option<Session> {
        let mut session = self.lock();
        if let Some(old) = session.take_if(|session| Instant::now() >= session.end) {
            old.is_over.cancel();
        }
        session.clone()
    }

    /// `false`: there was none.
    pub fn cancel(&self) -> bool {
        self.replace(None)
    }

    fn replace(&self, new: Option<Session>) -> bool {
        let before = std::mem::replace(&mut *self.lock(), new);
        before.inspect(|session| session.is_over.cancel()).is_some()
    }

    fn lock(&self) -> MutexGuard<'_, Option<Session>> {
        self.session.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Begins with the one connected pad. The inner error is the sentence for the page. Blocks.
///
/// With two of them nobody knows which one is in the owner's hands, and a mapping of the wrong pad is worse
/// than none: it lasts.
pub fn start(app: &App) -> std::result::Result<Session, String> {
    let mut pads: HashMap<String, PadInfo> = HashMap::new();
    for pad in app.machine.pad_reader.pads().into_iter().filter(|pad| pad.is_pad) {
        pads.entry(roster::place_key(&pad)).or_insert(pad);
    }
    let count = pads.len();
    let mut pads = pads.into_iter();
    let (key, pad) = match (pads.next(), count) {
        (None, _) => return Err("Connect the controller you want to map.".to_owned()),
        (Some(one), 1) => one,
        _ => {
            return Err(format!("{count} controllers are connected. Leave only the one you want to map."));
        }
    };
    let seen = app.controllers.sdl.find(app, SdlVersion::Sdl2, &pad).unwrap_or_else(|error| {
        log::warn!("the mapping wizard could not ask SDL: {}", error.words());
        None
    });
    // Without the reader's own GUID in its place: it is the one of another driver for a pad of Sony.
    let guids: Vec<String> = seen
        .map(|seen| without_checksum(&seen.guid.to_lowercase()))
        .filter(|guid| guid.len() == 32)
        .into_iter()
        .collect();
    if guids.is_empty() {
        return Err("GameCore cannot identify this controller, so it cannot be mapped.".to_owned());
    }
    if !app.machine.pad_reader.pads().iter().any(|present| present.device == pad.device) {
        return Err("The controller was found, then lost again. Reconnect it.".to_owned());
    }
    let resolved = names::resolve(app, &pad);
    let date = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let session = Session {
        id: format!("{key}-{date}"),
        name: names::for_a_person(app, &pad, &resolved),
        pad,
        guids,
        end: Instant::now() + LIFE,
        is_over: CancellationToken::new(),
    };
    log::info!("mapping {} ({})", session.name, session.guids.join(", "));
    app.controllers.capture.replace(Some(session.clone()));
    Ok(session)
}

/// What was saved, as the page reads it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Saved {
    pub controller: String,
    /// Ready to be sent to the community's file.
    pub lines: Vec<String>,
    /// How many of them SDL is told.
    pub served: usize,
    pub bindings: usize,
    /// Controls every pad should have, and this one was not given.
    pub missing: Vec<&'static str>,
    pub database: String,
}

/// Files the mapping and ends the session. The inner error is the sentence for the page. Blocks.
pub fn commit(
    app: &App,
    bindings: &BTreeMap<String, String>,
    name: &str,
) -> Result<std::result::Result<Saved, String>> {
    let Some(session) = app.controllers.capture.present() else {
        return Ok(Err(ENDED.to_owned()));
    };
    // The tokens go into a file every SDL reads: nothing but a token does.
    let given = |step: &Step| {
        let token = bindings.get(step.field)?;
        (!token.contains(char::is_whitespace) && Input::read(token).is_some()).then_some(token.as_str())
    };
    let fields: Vec<(&str, &str)> =
        STEPS.iter().filter_map(|step| Some((step.field, given(step)?))).collect();
    if fields.is_empty() {
        return Ok(Err("No button was captured.".to_owned()));
    }
    let is_name = |name: &&str| !as_field(name).trim().is_empty();
    let name = [name.trim(), session.name.as_str()].into_iter().find(is_name).unwrap_or(NO_NAME);
    let system = app.machine.capabilities.system;
    let lines: Vec<String> =
        session.guids.iter().map(|guid| mapping_line(guid, name, &fields, system)).collect();
    let served = app.controllers.mappings.save(&lines)?;
    app.controllers.capture.cancel();
    app.controllers.sdl.forget();
    log::info!("{name}: {} bindings saved, {served} of {} lines served", fields.len(), lines.len());
    let mut missing: Vec<&str> = STEPS
        .iter()
        .filter(|step| !step.is_optional && given(step).is_none())
        .map(|step| step.field)
        .collect();
    missing.sort_unstable();
    Ok(Ok(Saved {
        controller: name.to_owned(),
        bindings: fields.len(),
        lines,
        served,
        missing,
        database: app.controllers.mappings.user_file().display().to_string(),
    }))
}

/// Said by every call that needs a session.
pub const ENDED: &str = "The mapping has ended. Start it again.";

/// The fields in the order of the steps, so that a pad mapped twice gives the same line.
fn mapping_line(guid: &str, name: &str, fields: &[(&str, &str)], system: Os) -> String {
    let name = as_field(name);
    let fields: String = fields.iter().map(|(field, token)| format!("{field}:{token},")).collect();
    format!("{guid},{name},{fields}platform:{},", platform_name(system))
}

/// Without what ends a field or a line.
fn as_field(name: &str) -> String {
    name.chars().map(|letter| if letter == ',' || letter.is_control() { ' ' } else { letter }).collect()
}

/// One edge of a control, as the page reads it. It needs both: a press held long skips a step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Press {
    pub binding: String,
    pub pressed: bool,
    pub kind: StepKind,
    /// The token for a trigger, which may have half an axis only.
    pub signed: String,
    pub code: u8,
    pub value: i32,
    pub node: String,
}

/// Turns what one pad says into presses.
pub struct Presses {
    device: DeviceId,
    /// Where each axis rests: a trigger rests at an end, a stick in the middle. Read again while the wizard
    /// runs: SDL only knows it after the first movement of some pads.
    pub rest: Vec<i16>,
    held: HashMap<(Part, u8), Press>,
}

/// What a raw number counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Part {
    Button,
    Axis,
    Hat,
}

impl Presses {
    pub fn new(pad: &PadInfo) -> Self {
        Self { device: pad.device.clone(), rest: pad.rest.clone(), held: HashMap::new() }
    }

    pub fn hear(&mut self, input: &RawInput) -> Vec<Press> {
        match *input {
            RawInput::Button { index, is_down } => {
                let token = is_down.then(|| format!("b{index}"));
                self.turn(Part::Button, index, i32::from(is_down), token.clone(), token, !is_down)
            }
            RawInput::Hat { index, value } => {
                // Two directions at once are none: which one is meant?
                let token = [1, 2, 4, 8].contains(&value).then(|| format!("h{index}.{value}"));
                self.turn(Part::Hat, index, i32::from(value), token.clone(), token, value == 0)
            }
            RawInput::Axis { index, value } => {
                let Some(rest) = self.rest.get(usize::from(index)).copied() else { return Vec::new() };
                let travel = f32::from(i16::MAX) + f32::from(rest.unsigned_abs());
                let moved = f32::from(value.abs_diff(rest)) / travel;
                let is_pressed = moved >= PRESSED;
                let token = is_pressed.then(|| format!("a{index}"));
                let signed = is_pressed.then(|| signed_axis(index, value, rest));
                self.turn(Part::Axis, index, i32::from(value), token, signed, moved <= RELEASED)
            }
        }
    }

    fn turn(
        &mut self,
        of: Part,
        index: u8,
        value: i32,
        token: Option<String>,
        signed: Option<String>,
        is_at_rest: bool,
    ) -> Vec<Press> {
        let mut edges = Vec::new();
        let released = |press: Press| Press { pressed: false, value, ..press };
        if let (Some(binding), Some(signed)) = (token, signed) {
            let kind = if of == Part::Button { StepKind::Button } else { StepKind::Axis };
            let node = self.device.0.clone();
            let press = Press { binding, pressed: true, kind, signed, code: index, value, node };
            let before = self.held.insert((of, index), press.clone());
            // A hat rolled from one direction to the next never came back to its rest.
            edges.extend(before.filter(|before| before.binding != press.binding).map(released));
            edges.push(press);
        } else if is_at_rest {
            // Only for what was pressed: anything else would be a button let go that nobody touched.
            edges.extend(self.held.remove(&(of, index)).map(released));
        }
        edges
    }
}

/// `a4` for an axis that rests at its end, whose whole travel is the trigger: `+a4` would be its upper half
/// only, and the trigger would answer from halfway. `+a4` or `-a4` when two triggers share an axis.
fn signed_axis(index: u8, value: i16, rest: i16) -> String {
    match (rest.unsigned_abs() > RESTS_AT_AN_END, value > rest) {
        (true, true) => format!("a{index}"),
        (true, false) => format!("a{index}~"),
        (false, true) => format!("+a{index}"),
        (false, false) => format!("-a{index}"),
    }
}

#[cfg(test)]
#[path = "capture_tests.rs"]
pub mod tests;
