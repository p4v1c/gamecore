//! Windows: Core Audio, and the undocumented interface the Sound settings page itself uses to choose an
//! output.

mod streams;

use std::ffi::c_void;

use windows::{
    Win32::{
        Devices::FunctionDiscovery::PKEY_Device_FriendlyName,
        Foundation::ERROR_NOT_FOUND,
        Media::Audio::{
            DEVICE_STATE_ACTIVE, ERole, Endpoints::IAudioEndpointVolume, IMMDevice, IMMDeviceEnumerator,
            MMDeviceEnumerator, eCommunications, eConsole, eMultimedia, eRender,
        },
        System::Com::{CLSCTX_ALL, CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, STGM_READ},
    },
    core::{GUID, HRESULT, HSTRING, IUnknown, PCWSTR, PWSTR},
};
use windows_core::interface;

use super::com;
use crate::{Audio, AudioLevel, AudioOutput, Error, LevelChange, Result, SoundStream};

#[derive(Default)]
pub struct WindowsAudio {
    names: streams::Names,
}

impl Audio for WindowsAudio {
    fn level(&self) -> Result<AudioLevel> {
        let volume = default_volume()?;
        // SAFETY: `volume` is a live interface; both calls only give a number back.
        let scalar = unsafe { volume.GetMasterVolumeLevelScalar() }.map_err(refused)?;
        // SAFETY: as above.
        let muted = unsafe { volume.GetMute() }.map_err(refused)?.as_bool();
        Ok(AudioLevel { percent: (scalar * 100.0).round().clamp(0.0, 100.0) as u8, muted })
    }

    fn outputs(&self) -> Result<Vec<AudioOutput>> {
        let devices = devices()?;
        let default = match default_device(&devices) {
            Ok(device) => Some(id_of(&device)?),
            Err(Error::Unavailable) => None,
            Err(error) => return Err(error),
        };
        // SAFETY: `devices` is a live interface.
        let active = unsafe { devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) }.map_err(refused)?;
        // SAFETY: `active` is a live interface.
        let count = unsafe { active.GetCount() }.map_err(refused)?;
        let mut outputs = Vec::new();
        for index in 0..count {
            // SAFETY: as above, and `index` is below the count.
            let device = unsafe { active.Item(index) }.map_err(refused)?;
            let id = id_of(&device)?;
            // One output without a name must not hide the others.
            let name = name_of(&device).filter(|name| !name.is_empty()).unwrap_or_else(|| id.clone());
            outputs.push(AudioOutput { is_default: default.as_ref() == Some(&id), id, name });
        }
        Ok(outputs)
    }

    fn set_volume(&self, percent: u8) -> Result<()> {
        let volume = default_volume()?;
        let scalar = f32::from(percent.min(100)) / 100.0;
        // SAFETY: `volume` is a live interface; no context is given to the listeners.
        unsafe { volume.SetMasterVolumeLevelScalar(scalar, std::ptr::null()) }.map_err(refused)?;
        if percent > 0 {
            // SAFETY: as above.
            unsafe { volume.SetMute(false, std::ptr::null()) }.map_err(refused)?;
        }
        Ok(())
    }

    fn choose_output(&self, id: &str) -> Result<()> {
        com::ensure();
        // SAFETY: COM is set up on this thread, and the class makes the interface asked for.
        let policy: IPolicyConfig =
            unsafe { CoCreateInstance(&POLICY_CONFIG, None, CLSCTX_ALL) }.map_err(refused)?;
        let id = HSTRING::from(id);
        for role in [eConsole, eMultimedia, eCommunications] {
            // SAFETY: `policy` is a live interface and `id` ends with a zero and outlives the call.
            unsafe { policy.set_default_endpoint(PCWSTR(id.as_ptr()), role) }.ok().map_err(refused)?;
        }
        Ok(())
    }

    fn keeps_levels(&self) -> bool {
        false
    }

    fn streams(&self) -> Result<Vec<SoundStream>> {
        streams::streams(&self.names)
    }

    /// Windows obeys for a frozen program too: the level is not applied by the program.
    fn set_stream(&self, id: &str, change: LevelChange) -> Result<()> {
        streams::set(id, change)
    }
}

fn refused(error: windows::core::Error) -> Error {
    if error.code() == ERROR_NOT_FOUND.to_hresult() {
        // No output at all.
        return Error::Unavailable;
    }
    Error::other(error.message())
}

fn devices() -> Result<IMMDeviceEnumerator> {
    com::ensure();
    // SAFETY: COM is set up on this thread, and the class makes the interface asked for.
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER) }.map_err(refused)
}

fn default_device(devices: &IMMDeviceEnumerator) -> Result<IMMDevice> {
    // SAFETY: `devices` is a live interface.
    unsafe { devices.GetDefaultAudioEndpoint(eRender, eConsole) }.map_err(refused)
}

fn default_volume() -> Result<IAudioEndpointVolume> {
    let device = default_device(&devices()?)?;
    // SAFETY: `device` is a live interface; this one takes no parameter.
    unsafe { device.Activate(CLSCTX_ALL, None) }.map_err(refused)
}

fn id_of(device: &IMMDevice) -> Result<String> {
    // SAFETY: `device` is a live interface.
    let id = unsafe { device.GetId() }.map_err(refused)?;
    Ok(take_text(id))
}

fn name_of(device: &IMMDevice) -> Option<String> {
    // SAFETY: `device` is a live interface.
    let store = unsafe { device.OpenPropertyStore(STGM_READ) }.ok()?;
    // SAFETY: the key is a constant that outlives the call.
    let name = unsafe { store.GetValue(&PKEY_Device_FriendlyName) }.ok()?;
    Some(name.to_string())
}

/// Copies a text COM has allocated for us, and frees it.
fn take_text(text: PWSTR) -> String {
    // SAFETY: COM gave a text that ends with a zero, and nobody else frees it.
    let copy = unsafe { text.to_string() }.unwrap_or_default();
    // SAFETY: allocated by COM for us, and not used after this.
    unsafe { CoTaskMemFree(Some(text.as_ptr().cast::<c_void>())) };
    copy
}

const POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

/// Not in any header of Microsoft, the same since Windows 7. Only its place in the table counts for a method
/// that is not called: none of the first ten is, so they are declared without their parameters.
#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    fn get_mix_format(&self) -> HRESULT;
    fn get_device_format(&self) -> HRESULT;
    fn reset_device_format(&self) -> HRESULT;
    fn set_device_format(&self) -> HRESULT;
    fn get_processing_period(&self) -> HRESULT;
    fn set_processing_period(&self) -> HRESULT;
    fn get_share_mode(&self) -> HRESULT;
    fn set_share_mode(&self) -> HRESULT;
    fn get_property_value(&self) -> HRESULT;
    fn set_property_value(&self) -> HRESULT;
    fn set_default_endpoint(&self, device: PCWSTR, role: ERole) -> HRESULT;
}
