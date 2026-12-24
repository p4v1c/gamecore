//! Can a game be seen on the TV, and through which display? Spec 05 §1.4, §1.11; 08 §1.14.

use crate::EnvChange;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesktopBlocker {
    /// Windows: nobody is signed in on the screen's session.
    NobodySignedIn,
    /// Windows: GameCore runs in another session than the one on the TV.
    AnotherSession,
}

pub trait DesktopAccess: Send + Sync {
    /// `None`: a game would be seen. Linux always answers `None`.
    fn launch_blocker(&self) -> Option<DesktopBlocker>;
    /// Linux: `DISPLAY`, `XAUTHORITY` and the session bus, found once and kept. Windows: nothing.
    fn child_env(&self) -> EnvChange;
    /// A launch failed: look for the display again next time.
    fn forget(&self);
}
