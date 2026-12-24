//! Power off and restart. The games were ended before. Spec 08 §1.16.

use crate::Result;

pub trait Power: Send + Sync {
    /// `force`: do not let another program refuse. Never on somebody's desktop.
    fn shut_down(&self, force: bool) -> Result<()>;
    fn restart(&self, force: bool) -> Result<()>;
    /// Whether the desktop is another session: leaving the console for it then ends every program of this one.
    fn is_desktop_apart(&self) -> bool;
    /// Asks whoever opened the desktop for GameCore again. `Unavailable` where the desktop is another session.
    fn leave_desktop(&self) -> Result<()>;
}
