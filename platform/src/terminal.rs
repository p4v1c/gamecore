//! What a person types at a prompt, without showing it.

#[cfg(target_os = "linux")]
use crate::linux::terminal as system;
#[cfg(windows)]
use crate::windows::terminal as system;

/// What is typed shows again when it is dropped.
pub struct HiddenTyping(#[expect(dead_code, reason = "held for its drop")] system::Shown);

/// `None`: nobody is at a terminal, or it cannot be asked.
///
/// Ctrl-C ends the program without a drop: the shell of the person puts the terminal right itself.
pub fn hide_typing() -> Option<HiddenTyping> {
    system::hide().map(HiddenTyping)
}
