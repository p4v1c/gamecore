//! Size and rate of the one screen GameCore uses. Spec 08 §1.8.

use serde::{Deserialize, Serialize};

use crate::Result;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DisplayMode {
    pub width: u32,
    pub height: u32,
    pub rate: f64,
    /// The compositor's own name of the mode, where one size and rate can appear twice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DisplayState {
    pub output: String,
    /// Largest first.
    pub modes: Vec<DisplayMode>,
    pub current: Option<DisplayMode>,
    /// `kscreen`, `xrandr` or `windows`: shown in the answer, decides nothing.
    pub tool: &'static str,
}

pub trait DisplayModes: Send + Sync {
    /// `Ok(None)`: no screen is connected.
    fn state(&self) -> Result<Option<DisplayState>>;
    /// `keep`: also after the next start (Windows' registry; Linux applies the backend's file itself).
    fn apply(&self, output: &str, mode: &DisplayMode, keep: bool) -> Result<()>;
}
