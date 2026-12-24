//! A 4K TV that offers three modes. `POST /api/dev/screen-gone {"gone": true}` disconnects it.

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use super::controls::{Controls, lock};
use crate::{DisplayMode, DisplayModes, DisplayState, Os, Result};

const OUTPUT: &str = "HDMI-A-1";

pub struct FakeDisplayModes {
    controls: Arc<Controls>,
    current: Mutex<DisplayMode>,
    is_gone: Arc<AtomicBool>,
}

fn modes() -> Vec<DisplayMode> {
    let mode = |(width, height, rate)| DisplayMode { width, height, rate, id: None };
    [(3840, 2160, 60.0), (1920, 1080, 120.0), (1920, 1080, 60.0)].map(mode).to_vec()
}

impl FakeDisplayModes {
    pub fn new(controls: &Arc<Controls>) -> Self {
        let is_gone = Arc::new(AtomicBool::new(false));
        let state = is_gone.clone();
        controls.on("screen-gone", serde_json::json!({"gone": true}), move |body| {
            state.store(body["gone"] != false, Ordering::SeqCst);
            Ok(())
        });
        let current = DisplayMode { width: 3840, height: 2160, rate: 60.0, id: None };
        Self { controls: controls.clone(), current: Mutex::new(current), is_gone }
    }
}

impl DisplayModes for FakeDisplayModes {
    fn state(&self) -> Result<Option<DisplayState>> {
        self.controls.check("display_modes")?;
        if self.is_gone.load(Ordering::SeqCst) {
            return Ok(None);
        }
        let tool = match self.controls.system {
            Os::Linux => "xrandr",
            Os::Windows => "windows",
        };
        let current = Some(lock(&self.current).clone());
        Ok(Some(DisplayState { output: OUTPUT.to_owned(), modes: modes(), current, tool }))
    }

    fn apply(&self, output: &str, mode: &DisplayMode, keep: bool) -> Result<()> {
        let DisplayMode { width, height, rate, .. } = mode;
        let kept = if keep { ", kept" } else { "" };
        self.controls.act("display_modes", format!("{output} {width}x{height}@{rate}{kept}"))?;
        *lock(&self.current) = mode.clone();
        Ok(())
    }
}
