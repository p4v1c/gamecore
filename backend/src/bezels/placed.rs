//! The answer for one game: which picture, and where its hole falls in the game's window.

use std::time::Duration;

use platform::Rect;
use serde::Serialize;
use serde_json::Value;

use super::{
    cascade::{Level, Shelf},
    drawn,
    hole::{Hole, Size},
};
use crate::{App, foundation::SystemId, library};

/// What every bezel is cut for. A window of this size stands for the whole screen, whatever that is.
const FULL_HD: Rect = Rect { x: 0, y: 0, w: 1920, h: 1080 };

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Placed {
    pub system_id: SystemId,
    pub source: Level,
    pub asset: Option<String>,
    /// To be sent back with a measure: only the server knows which console this was.
    pub console: Option<String>,
    pub hole: Option<Rect>,
    /// What the hole was measured in.
    pub frame: Option<Size>,
    /// Before the correction: what a correction is filed under, or it would be learned against itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub announced: Option<Rect>,
    /// Whether looking at the game would teach something: not behind a picture, which covers all but its hole.
    pub measure: bool,
}

/// One system in `overlays.json`. An update never touches this file and a player may write in it: what is
/// not understood counts as absent.
pub struct Declared {
    pub classes: Vec<String>,
    pub window: Rect,
    hole: Option<Hole>,
    pub timeout: Duration,
}

impl Declared {
    /// Blocks.
    pub fn read(app: &App, system: &SystemId) -> Self {
        let geometry = app.bezels.geometry.read();
        let row = geometry.get(system.as_str()).unwrap_or(&Value::Null);
        let rect = |name: &str| {
            let rect = serde_json::from_value::<Rect>(row.get(name)?.clone()).ok();
            rect.filter(|rect| rect.w > 0 && rect.h > 0)
        };
        let frame = |name: &str, usual| {
            let length = row.pointer(&format!("/hole/{name}")).and_then(Value::as_u64);
            length.and_then(|length| u32::try_from(length).ok()).filter(|length| *length > 0).unwrap_or(usual)
        };
        let hole = rect("hole").and_then(|Rect { x, y, w, h }| {
            let (x, y) = (u32::try_from(x).ok()?, u32::try_from(y).ok()?);
            let (frame_w, frame_h) = (frame("frame_w", FULL_HD.w), frame("frame_h", FULL_HD.h));
            Some(Hole { x, y, w, h, frame_w, frame_h })
        });
        let classes = row.pointer("/wm_class/linux").and_then(Value::as_array).into_iter().flatten();
        Self {
            classes: classes.filter_map(|class| class.as_str().map(str::to_owned)).collect(),
            window: rect("window_rect").unwrap_or(FULL_HD),
            hole,
            timeout: Duration::from_secs(
                row.get("watch_timeout_s").and_then(Value::as_u64).unwrap_or(30).clamp(1, 600),
            ),
        }
    }

    pub fn size(&self) -> Size {
        Size { w: self.window.w, h: self.window.h }
    }

    /// `None`: the whole screen. The file says 1920x1080 at the corner on every PC, a 4K one too.
    pub fn place(&self) -> Option<Rect> {
        Some(self.window).filter(|window| (window.x, window.y) != (0, 0))
    }
}

/// "off", a file name, or `None` for "decide by itself".
pub fn choice(app: &App, system: &SystemId, rom: Option<&str>) -> Option<String> {
    let choices = app.bezels.choices.read();
    choices.get(system.as_str())?.get(library::identity(rom?)?)?.as_str().map(str::to_owned)
}

/// Reads the pictures. Blocks.
pub fn place(app: &App, shelf: &Shelf, system: &SystemId, rom: Option<&str>, declared: &Declared) -> Placed {
    let (level, png) = shelf.find(rom, choice(app, system, rom).as_deref());
    let console = shelf.console_of(rom).map(|console| console.id.clone());
    // A picture whose hole cannot be read is drawn all the same.
    let hole = png.as_deref().and_then(|png| Hole::of_file(app, png)).or(declared.hole);
    let hole = hole.filter(|_| level != Level::Off);
    let announced = hole.map(|hole| hole.stretched_to(declared.size()));
    let seen =
        announced.and_then(|hole| drawn::correction(app, shelf, system.as_str(), console.as_deref(), &hole));
    Placed {
        system_id: system.clone(),
        source: if level == Level::None && hole.is_some() { Level::Declared } else { level },
        measure: announced.is_some() && seen.is_none() && png.is_none(),
        asset: png.map(|png| shelf.address(&png)),
        console,
        hole: seen.or(announced),
        frame: hole.map(|hole| Size { w: hole.frame_w, h: hole.frame_h }),
        announced,
    }
}
