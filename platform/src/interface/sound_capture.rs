//! The sound of the PC without one program, for the screen share of Discord. Spec 09 §1.8, §5.

use std::io::Write;

use crate::Result;

pub trait SoundCapture: Send + Sync {
    /// Writes everything the PC plays except process `own` and its children, until `out` refuses:
    /// 48 kHz, stereo, signed 16 bits little endian, whole frames only.
    fn record(&self, own: u32, out: &mut dyn Write) -> Result<()>;
}
