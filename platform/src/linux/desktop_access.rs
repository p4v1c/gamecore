//! Linux: desktop access. Not written yet: every answer is "unavailable".

use crate::{DesktopAccess, DesktopBlocker, EnvChange};

#[derive(Default)]
pub struct LinuxDesktopAccess;

impl DesktopAccess for LinuxDesktopAccess {
    fn launch_blocker(&self) -> Option<DesktopBlocker> {
        None
    }

    fn child_env(&self) -> EnvChange {
        EnvChange::default()
    }

    fn forget(&self) {}
}
