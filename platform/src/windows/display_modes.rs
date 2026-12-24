//! Windows: the modes of the primary screen. Rates are whole numbers here: 59.94 Hz reads as 59.

use std::collections::BTreeSet;

use windows::{
    Win32::Graphics::Gdi::{
        CDS_NORESET, CDS_TYPE, CDS_UPDATEREGISTRY, ChangeDisplaySettingsExW, DEVMODEW,
        DISPLAY_DEVICE_ATTACHED_TO_DESKTOP, DISPLAY_DEVICE_PRIMARY_DEVICE, DISPLAY_DEVICEW,
        DM_DISPLAYFREQUENCY, DM_PELSHEIGHT, DM_PELSWIDTH, ENUM_CURRENT_SETTINGS, ENUM_DISPLAY_SETTINGS_MODE,
        EnumDisplayDevicesW, EnumDisplaySettingsW,
    },
    core::{HSTRING, PCWSTR},
};

use crate::{DisplayMode, DisplayModes, DisplayState, Error, Result};

const BITS_PER_PIXEL: u32 = 32;

#[derive(Default)]
pub struct WindowsDisplayModes;

impl DisplayModes for WindowsDisplayModes {
    fn state(&self) -> Result<Option<DisplayState>> {
        let Some(output) = primary_output() else { return Ok(None) };
        let name = HSTRING::from(&output);
        let raw = (0..).map_while(|index| settings(&name, ENUM_DISPLAY_SETTINGS_MODE(index)));
        let modes =
            unique_modes(raw.map(|mode| {
                (mode.dmPelsWidth, mode.dmPelsHeight, mode.dmDisplayFrequency, mode.dmBitsPerPel)
            }));
        let current = settings(&name, ENUM_CURRENT_SETTINGS)
            .map(|mode| display_mode(mode.dmPelsWidth, mode.dmPelsHeight, mode.dmDisplayFrequency));
        Ok(Some(DisplayState { output, modes, current, tool: "windows" }))
    }

    /// Only for this session, unless `keep`: a black screen must not come back at the next start.
    fn apply(&self, output: &str, mode: &DisplayMode, keep: bool) -> Result<()> {
        let output = HSTRING::from(output);
        let mut wanted = settings(&output, ENUM_CURRENT_SETTINGS).ok_or(Error::Unavailable)?;
        wanted.dmPelsWidth = mode.width;
        wanted.dmPelsHeight = mode.height;
        wanted.dmDisplayFrequency = mode.rate.round() as u32;
        wanted.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY;
        // Written without a change: the mode to keep is on the screen already.
        let flags = if keep { CDS_UPDATEREGISTRY | CDS_NORESET } else { CDS_TYPE(0) };
        // SAFETY: the name ends with a zero; it and `wanted`, which says its own size, outlive the call.
        let answer = unsafe {
            ChangeDisplaySettingsExW(PCWSTR(output.as_ptr()), Some(&raw const wanted), None, flags, None)
        };
        match why(answer.0) {
            None => Ok(()),
            Some(why) => Err(Error::Other(why)),
        }
    }
}

/// `\\.\DISPLAY1`, usually.
fn primary_output() -> Option<String> {
    let used = DISPLAY_DEVICE_ATTACHED_TO_DESKTOP | DISPLAY_DEVICE_PRIMARY_DEVICE;
    let mut device = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
    for index in 0.. {
        // SAFETY: no name asks for the adapters; `device` says its own size.
        if !unsafe { EnumDisplayDevicesW(PCWSTR::null(), index, &raw mut device, 0) }.as_bool() {
            break;
        }
        if device.StateFlags & used == used {
            let name = device.DeviceName;
            return Some(String::from_utf16_lossy(name.split(|unit| *unit == 0).next().unwrap_or(&name)));
        }
    }
    None
}

/// `None`: past the last mode, or a screen that has none.
fn settings(output: &HSTRING, which: ENUM_DISPLAY_SETTINGS_MODE) -> Option<DEVMODEW> {
    let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
    // SAFETY: the name ends with a zero and outlives the call; `mode` says its own size.
    unsafe { EnumDisplaySettingsW(PCWSTR(output.as_ptr()), which, &raw mut mode) }.as_bool().then_some(mode)
}

/// Width, height, rate and depth. Windows lists a mode once for each way to scale it: one to the player.
fn unique_modes(raw: impl Iterator<Item = (u32, u32, u32, u32)>) -> Vec<DisplayMode> {
    let seen: BTreeSet<_> = raw
        // A rate of 0 or 1 is "the one of the driver".
        .filter(|(.., rate, bits)| *bits == BITS_PER_PIXEL && *rate > 1)
        .map(|(width, height, rate, _)| (width, height, rate))
        .collect();
    seen.into_iter().rev().map(|(width, height, rate)| display_mode(width, height, rate)).collect()
}

fn display_mode(width: u32, height: u32, rate: u32) -> DisplayMode {
    DisplayMode { width, height, rate: f64::from(rate), id: None }
}

/// `DISP_CHANGE_*`.
fn why(code: i32) -> Option<String> {
    let known = match code {
        0 => return None,
        1 => "Windows needs a restart for this mode",
        -1 => "The driver refused the mode",
        -2 => "The display does not support that mode",
        -3 => "Could not save the mode",
        -4 => "Invalid flags",
        -5 => "Invalid parameter",
        -6 => "The display adapter is busy",
        _ => return Some(format!("Windows refused the mode (code {code})")),
    };
    Some(known.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mode_is_listed_once_and_the_largest_first() {
        let raw = [
            (1280, 720, 60, 32),
            (1920, 1080, 60, 32),
            (1920, 1080, 60, 32),
            (1920, 1080, 120, 32),
            (3840, 2160, 60, 16),
            (800, 600, 1, 32),
        ];
        let wanted = [(1920, 1080, 120), (1920, 1080, 60), (1280, 720, 60)];
        assert_eq!(unique_modes(raw.into_iter()), wanted.map(|(w, h, r)| display_mode(w, h, r)));
    }

    #[test]
    fn a_refusal_has_a_reason() {
        assert_eq!(why(0), None);
        assert_eq!(why(-2).unwrap(), "The display does not support that mode");
        assert_eq!(why(-99).unwrap(), "Windows refused the mode (code -99)");
    }
}
