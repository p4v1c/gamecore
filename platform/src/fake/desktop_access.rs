//! `POST /api/dev/signed-out {"signedOut": true}`: nobody is signed in on the TV.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use super::controls::Controls;
use crate::{DesktopAccess, DesktopBlocker, EnvChange};

pub struct FakeDesktopAccess {
    controls: Arc<Controls>,
    is_signed_out: Arc<AtomicBool>,
}

impl FakeDesktopAccess {
    pub fn new(controls: &Arc<Controls>) -> Self {
        let is_signed_out = Arc::new(AtomicBool::new(false));
        let state = is_signed_out.clone();
        controls.on("signed-out", serde_json::json!({"signedOut": true}), move |body| {
            state.store(body["signedOut"] != false, Ordering::SeqCst);
            Ok(())
        });
        Self { controls: controls.clone(), is_signed_out }
    }
}

impl DesktopAccess for FakeDesktopAccess {
    fn launch_blocker(&self) -> Option<DesktopBlocker> {
        self.is_signed_out.load(Ordering::SeqCst).then_some(DesktopBlocker::NobodySignedIn)
    }

    fn child_env(&self) -> EnvChange {
        EnvChange::default()
    }

    fn forget(&self) {
        let _ = self.controls.act("desktop_access", "forget");
    }
}
