//! Windows: whose desktop is on the TV.
//!
//! A window opens on the desktop of the session its process belongs to. Only the session of the console is on
//! the TV: session 0 has no desktop anybody sees, and a Remote Desktop session draws on another machine.

use windows::{
    Win32::System::RemoteDesktop::{
        WTSFreeMemory, WTSGetActiveConsoleSessionId, WTSQuerySessionInformationW, WTSUserName,
    },
    core::PWSTR,
};

use super::processes::own_session;
use crate::{DesktopAccess, DesktopBlocker, EnvChange};

/// While no session is attached to the console: users are being switched.
const NO_SESSION: u32 = u32::MAX;
/// SDL would read the pads by another way than the settings written for them.
const PAD_DEFAULTS: [&str; 2] = ["SDL_JOYSTICK_RAWINPUT", "SDL_JOYSTICK_WGI"];

#[derive(Default)]
pub struct WindowsDesktopAccess;

impl DesktopAccess for WindowsDesktopAccess {
    /// A dark screen refuses nothing.
    fn launch_blocker(&self) -> Option<DesktopBlocker> {
        // SAFETY: a plain call.
        let console = unsafe { WTSGetActiveConsoleSessionId() };
        if console == NO_SESSION || !has_user(console) {
            return Some(DesktopBlocker::NobodySignedIn);
        }
        (own_session() != Some(console)).then_some(DesktopBlocker::AnotherSession)
    }

    fn child_env(&self) -> EnvChange {
        let unset = PAD_DEFAULTS.into_iter().filter(|name| std::env::var_os(name).is_none());
        EnvChange { set: unset.map(|name| (name.into(), "0".into())).collect(), remove: Vec::new() }
    }

    fn forget(&self) {}
}

fn has_user(session: u32) -> bool {
    let (mut name, mut size) = (PWSTR::null(), 0);
    // SAFETY: both places live through the call; the text is given back below.
    let asked =
        unsafe { WTSQuerySessionInformationW(None, session, WTSUserName, &raw mut name, &raw mut size) };
    if asked.is_err() || name.is_null() {
        return false;
    }
    // SAFETY: the text ends with a zero.
    let has_user = !unsafe { name.as_wide() }.is_empty();
    // SAFETY: the text of the call above, not read any more.
    unsafe { WTSFreeMemory(name.as_ptr().cast()) };
    has_user
}
