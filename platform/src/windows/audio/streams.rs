//! The programs that play: the sessions of Windows' volume mixer, one per process and output.

use std::{
    collections::HashMap,
    ffi::c_void,
    path::Path,
    ptr, slice,
    sync::{Mutex, PoisonError},
};

use windows::{
    Win32::{
        Media::Audio::{
            AudioSessionStateActive, AudioSessionStateExpired, DEVICE_STATE_ACTIVE, IAudioSessionControl2,
            IAudioSessionManager2, IMMDevice, ISimpleAudioVolume, eRender,
        },
        Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW},
        System::Com::CLSCTX_ALL,
    },
    core::{HSTRING, Interface},
};

use super::{devices, refused, take_text};
use crate::{
    AudioLevel, INTERFACE_SOUND, LevelChange, Result, SoundStream,
    windows::{
        game_windows::INTERFACE,
        processes::{image_name, image_path},
    },
};

const LONGEST_NAME: usize = 60;

/// What each program calls itself, by its file: read once, the list is asked five times a second.
#[derive(Default)]
pub struct Names(Mutex<HashMap<String, String>>);

impl Names {
    fn of(&self, path: &str) -> String {
        let mut names = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        names.entry(path.to_owned()).or_insert_with(|| name_of(path)).clone()
    }
}

pub fn streams(names: &Names) -> Result<Vec<SoundStream>> {
    // One that ends meanwhile must not hide the others.
    Ok(sessions()?.iter().filter_map(|session| read(session, names).ok().flatten()).collect())
}

pub fn set(id: &str, change: LevelChange) -> Result<()> {
    for session in sessions()? {
        // SAFETY: `session` is a live interface, and the text it gives is ours to free.
        if unsafe { session.GetSessionInstanceIdentifier() }.map(take_text).is_ok_and(|its| its == id) {
            return apply(&session, change).map_err(refused);
        }
    }
    // It has ended, and nobody hears it.
    Ok(())
}

fn apply(session: &IAudioSessionControl2, change: LevelChange) -> windows::core::Result<()> {
    let volume: ISimpleAudioVolume = session.cast()?;
    if let Some(percent) = change.percent {
        // SAFETY: `volume` is a live interface; no context is given to the listeners.
        unsafe { volume.SetMasterVolume(f32::from(percent.min(100)) / 100.0, ptr::null()) }?;
    }
    if let Some(muted) = change.muted {
        // SAFETY: as above.
        unsafe { volume.SetMute(muted, ptr::null()) }?;
    }
    Ok(())
}

/// Of every output: a program may have chosen its own.
fn sessions() -> Result<Vec<IAudioSessionControl2>> {
    let devices = devices()?;
    // SAFETY: `devices` is a live interface.
    let active = unsafe { devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) }.map_err(refused)?;
    // SAFETY: `active` is a live interface.
    let count = unsafe { active.GetCount() }.map_err(refused)?;
    let mut found = Vec::new();
    for index in 0..count {
        // SAFETY: as above, and `index` is below the count.
        let of_output = unsafe { active.Item(index) }.and_then(|output| sessions_of(&output));
        // An output that goes must not hide the others.
        found.extend(of_output.unwrap_or_default());
    }
    Ok(found)
}

fn sessions_of(output: &IMMDevice) -> windows::core::Result<Vec<IAudioSessionControl2>> {
    // SAFETY: `output` is a live interface; this one takes no parameter.
    let manager: IAudioSessionManager2 = unsafe { output.Activate(CLSCTX_ALL, None) }?;
    // SAFETY: `manager` is a live interface.
    let list = unsafe { manager.GetSessionEnumerator() }?;
    // SAFETY: `list` is a live interface.
    let count = unsafe { list.GetCount() }?;
    // SAFETY: as above, and `index` is below the count.
    let session = |index| unsafe { list.GetSession(index) }.and_then(|session| session.cast());
    Ok((0..count).filter_map(|index| session(index).ok()).collect())
}

/// `None`: over, or the sounds of Windows itself.
fn read(session: &IAudioSessionControl2, names: &Names) -> windows::core::Result<Option<SoundStream>> {
    // SAFETY: `session` is a live interface; the call only gives a number back.
    let process = unsafe { session.GetProcessId() }?;
    // SAFETY: as above.
    let state = unsafe { session.GetState() }?;
    if process == 0 || state == AudioSessionStateExpired {
        return Ok(None);
    }
    let volume: ISimpleAudioVolume = session.cast()?;
    // SAFETY: `volume` is a live interface; the call only gives a number back.
    let scalar = unsafe { volume.GetMasterVolume() }?;
    // SAFETY: as above.
    let muted = unsafe { volume.GetMute() }?.as_bool();
    // SAFETY: `session` is a live interface, and the text it gives is ours to free.
    let id = take_text(unsafe { session.GetSessionInstanceIdentifier() }?);
    // The browser, Discord and the TV pages are the same file: who asks knows them by their process.
    let is_shell = INTERFACE.contains(&image_name(process).as_str());
    let path = image_path(process);
    // The server's own program plays nothing: it records a shared screen, in the job of Discord. Its level is
    // the one friends hear the game at, so it must not be Discord's (seen in a VM with the Python edition).
    let is_recorder = path == image_path(std::process::id());
    Ok(Some(SoundStream {
        id,
        sound_id: (is_shell || is_recorder).then(|| INTERFACE_SOUND.to_owned()),
        process: (!is_recorder).then_some(process),
        name: names.of(&path),
        is_playing: state == AudioSessionStateActive,
        level: AudioLevel { percent: (scalar * 100.0).round().clamp(0.0, 100.0) as u8, muted },
    }))
}

/// As the volume mixer shows it: "Firefox". Else the name of the file.
fn name_of(path: &str) -> String {
    let stem = || Path::new(path).file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let said = description(path).unwrap_or_default().replace(char::is_control, " ");
    let said = said.split_whitespace().collect::<Vec<_>>().join(" ");
    let name = if said.is_empty() { stem() } else { said };
    name.chars().take(LONGEST_NAME).collect()
}

fn description(path: &str) -> Option<String> {
    let path = HSTRING::from(path);
    // SAFETY: the path lives through the call.
    let size = unsafe { GetFileVersionInfoSizeW(&path, None) };
    if size == 0 {
        return None;
    }
    // Of a type that has the alignment of what is read in it.
    let mut block = vec![0u32; (size as usize).div_ceil(size_of::<u32>())];
    // SAFETY: the buffer is at least as long as the size given.
    unsafe { GetFileVersionInfoW(&path, None, size, block.as_mut_ptr().cast()) }.ok()?;
    let languages = query(&block, r"\VarFileInfo\Translation")?;
    let [language, page] = *languages.get(..2)? else { return None };
    let said = query(&block, &format!(r"\StringFileInfo\{language:04x}{page:04x}\FileDescription"))?;
    Some(String::from_utf16_lossy(said).trim_end_matches('\0').to_owned())
}

/// Both values that are asked for are made of 16-bit units, whatever the unit Windows counts them in.
fn query<'a>(block: &'a [u32], what: &str) -> Option<&'a [u16]> {
    let (mut value, mut length) = (ptr::null_mut::<c_void>(), 0u32);
    // SAFETY: the block was filled by `GetFileVersionInfoW`; the name and both places live through the call.
    let is_there = unsafe {
        VerQueryValueW(block.as_ptr().cast(), &HSTRING::from(what), &raw mut value, &raw mut length)
    };
    if !is_there.as_bool() || value.is_null() {
        return None;
    }
    // A text is counted in letters, and the languages in bytes.
    let units = if what.starts_with(r"\Var") { length as usize / 2 } else { length as usize };
    // SAFETY: the value is inside `block`, which the answer borrows, aligned for 16 bits, and this long.
    Some(unsafe { slice::from_raw_parts(value.cast::<u16>(), units) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_called_as_the_volume_mixer_calls_it() {
        // In the language of this Windows.
        assert!(!["explorer", ""].contains(&name_of(r"C:\Windows\explorer.exe").as_str()));
        assert_eq!(name_of(r"C:\nowhere\player.exe"), "player");
        assert_eq!(name_of(""), "");
    }
}
