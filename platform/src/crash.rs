//! Named places where a test cuts the power.

/// Ends the program here, at once, when `GAMECORE_CRASH_AT` names this point. Nothing in a release.
#[cfg(feature = "fake")]
pub fn crash_point(name: &str) {
    /// Tells a cut from any other failure.
    const CUT: i32 = 99;
    if std::env::var("GAMECORE_CRASH_AT").is_ok_and(|wanted| wanted == name) {
        std::process::exit(CUT);
    }
}

#[cfg(not(feature = "fake"))]
#[inline(always)]
pub fn crash_point(_name: &str) {}
