//! Power off, restart, leave for the desktop. The games were ended before. Spec 08 §1.16.

use crate::Result;

pub trait Power: Send + Sync {
    /// `force`: do not let another program refuse. Never on somebody's desktop.
    fn shut_down(&self, force: bool) -> Result<()>;
    fn restart(&self, force: bool) -> Result<()>;
    /// Console mode: ends GameCore's session and shows the desktop.
    fn leave_to_desktop(&self) -> Result<()>;
}
