//! The pads as Windows' old joystick API (winmm) numbers them. Port of the Python `platform/winmm.py`.
//!
//! DirectInput is asked: those numbers are its own, and it also says which pad each one is. Each question is a
//! process of its own (`gamecore probe-joysticks`): one that lives on misses the pads plugged in since, and
//! crashes on those taken away.

use std::{
    ffi::c_void, fs::OpenOptions, mem::size_of, os::windows::io::AsRawHandle, process::Command,
    time::Duration,
};

use windows::{
    Win32::{
        Devices::{
            DeviceAndDriverInstallation::{
                CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CM_Get_Device_IDW, CM_Get_Device_Interface_ListW,
                CM_Get_Parent, CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW, CR_SUCCESS,
            },
            HumanInterfaceDevice::{
                DI8DEVCLASS_GAMECTRL, DIDEVICEINSTANCEW, DIEDFL_ATTACHEDONLY, DIPROP_GUIDANDPATH,
                DIPROP_JOYSTICKID, DIPROPDWORD, DIPROPGUIDANDPATH, DIPROPHEADER, DIRECTINPUT_VERSION,
                DirectInput8Create, IDirectInput8W, IDirectInputDevice8W,
            },
        },
        Foundation::{HANDLE, HINSTANCE},
        System::{IO::DeviceIoControl, LibraryLoader::GetModuleHandleW},
    },
    core::{BOOL, GUID, HSTRING, Interface},
};

use crate::{Error, Joystick, Result, command};

/// `GUID_DEVINTERFACE_XUSB`: Windows' driver of the Xbox pads.
const XBOX_DRIVER: GUID = GUID::from_u128(0xec87f1e3_c13b_4100_b5f7_8b84d54260cb);
/// `IOCTL_XUSB_GET_LED_STATE`.
const GET_LIGHT: u32 = 0x8000_E008;
/// The light of slot 0 is 2 while it blinks and 6 after; the next slots follow. XInput tells its pads apart
/// by it.
const FIRST_LIGHT: u8 = 2;
const LAST_LIGHT: u8 = 9;

pub fn ask(limit: Duration) -> Result<Vec<Joystick>> {
    let answer = command::ask(Command::new(std::env::current_exe()?).arg("probe-joysticks"), limit)?;
    if !answer.is_success() {
        return Err(Error::other(answer.complaint()));
    }
    serde_json::from_str(&answer.stdout).map_err(Error::other)
}

/// Answers in this process, which must end afterwards.
pub fn probe() -> Result<Vec<Joystick>> {
    let input = direct_input().map_err(Error::other)?;
    let mut plugged = Vec::<DIDEVICEINSTANCEW>::new();
    // SAFETY: the list outlives the call, which alone runs the callback.
    unsafe {
        let list = (&raw mut plugged).cast::<c_void>();
        input.EnumDevices(DI8DEVCLASS_GAMECTRL, Some(keep), list, DIEDFL_ATTACHEDONLY)
    }
    .map_err(Error::other)?;
    let found: windows::core::Result<Vec<_>> =
        plugged.iter().map(|device| describe(&input, device)).collect();
    let mut found = found.map_err(Error::other)?;
    found.sort();
    Ok(found)
}

fn direct_input() -> windows::core::Result<IDirectInput8W> {
    let mut input = None::<IDirectInput8W>;
    let place = (&raw mut input).cast::<*mut c_void>();
    // SAFETY: without a name, it is this program, which stays.
    let program = HINSTANCE::from(unsafe { GetModuleHandleW(None) }?);
    // SAFETY: the interface asked for is the one of the place given, which is empty or a whole object after.
    unsafe { DirectInput8Create(program, DIRECTINPUT_VERSION, &IDirectInput8W::IID, place, None) }?;
    input.ok_or_else(windows::core::Error::empty)
}

/// SAFETY: Windows calls it with a device that is good during the call, and with the list `probe` gives.
unsafe extern "system" fn keep(device: *mut DIDEVICEINSTANCEW, list: *mut c_void) -> BOOL {
    // SAFETY: the list of `probe`, which nothing else uses meanwhile.
    let list = unsafe { &mut *list.cast::<Vec<DIDEVICEINSTANCEW>>() };
    // SAFETY: a whole device, copied at once.
    list.push(unsafe { *device });
    BOOL(1)
}

fn describe(input: &IDirectInput8W, found: &DIDEVICEINSTANCEW) -> windows::core::Result<Joystick> {
    let header = |size: usize| DIPROPHEADER {
        dwSize: size as u32,
        dwHeaderSize: size_of::<DIPROPHEADER>() as u32,
        ..DIPROPHEADER::default()
    };
    let mut number = DIPROPDWORD { diph: header(size_of::<DIPROPDWORD>()), dwData: 0 };
    let mut place =
        DIPROPGUIDANDPATH { diph: header(size_of::<DIPROPGUIDANDPATH>()), ..DIPROPGUIDANDPATH::default() };
    let mut device = None::<IDirectInputDevice8W>;
    // SAFETY: the place is empty, or a whole object after.
    unsafe { input.CreateDevice(&found.guidInstance, &raw mut device, None) }?;
    let device = device.ok_or_else(windows::core::Error::empty)?;
    // SAFETY: a number is written in the structure of a number, whose size it says.
    unsafe { device.GetProperty(&DIPROP_JOYSTICKID, (&raw mut number).cast()) }?;
    // SAFETY: a path is written in the structure of a path, whose size it says.
    unsafe { device.GetProperty(&DIPROP_GUIDANDPATH, (&raw mut place).cast()) }?;
    let path = text(&place.wszPath);
    // `MAKELONG(vendor, product)`.
    let ids = found.guidProduct.data1;
    Ok(Joystick {
        number: number.dwData,
        vendor: (ids & 0xffff) as u16,
        product: (ids >> 16) as u16,
        path: xbox_slot(&path).map_or(path, |slot| format!("XInput#{slot}")),
    })
}

fn text(units: &[u16]) -> String {
    String::from_utf16_lossy(units.split(|unit| *unit == 0).next().unwrap_or_default())
}

/// `None`: Windows' Xbox driver does not run the pad at that path, or does not say its slot.
fn xbox_slot(path: &str) -> Option<u8> {
    let device = OpenOptions::new().read(true).write(true).open(xbox_driver(&device_id(path)?)?).ok()?;
    let (question, mut answer) = ([1_u8, 1, 0], [0_u8; 3]);
    // SAFETY: the handle is open for the whole call; both buffers outlive it and are given with their sizes.
    unsafe {
        DeviceIoControl(
            HANDLE(device.as_raw_handle()),
            GET_LIGHT,
            Some(question.as_ptr().cast()),
            question.len() as u32,
            Some(answer.as_mut_ptr().cast()),
            answer.len() as u32,
            Some(&mut 0),
            None,
        )
    }
    .ok()?;
    slot_of(answer[2])
}

fn slot_of(light: u8) -> Option<u8> {
    (FIRST_LIGHT..=LAST_LIGHT).contains(&light).then(|| (light - FIRST_LIGHT) % 4)
}

/// `HID\VID_045E&PID_02FF&IG_00\8&...` of `\\?\hid#vid_045e&pid_02ff&ig_00#8&...#{...}`. `IG_` is in the path
/// of every pad of the Xbox driver, and of no other.
fn device_id(path: &str) -> Option<String> {
    if !path.to_lowercase().contains("&ig_") {
        return None;
    }
    let parts: Vec<_> = path.strip_prefix(r"\\?\")?.split('#').take(3).collect();
    Some(parts.join("\\"))
}

/// The path of the driver's own device: it is above the pad's.
fn xbox_driver(id: &str) -> Option<String> {
    let mut device = 0;
    // SAFETY: the id ends with a zero and outlives the call.
    let answer = unsafe { CM_Locate_DevNodeW(&raw mut device, &HSTRING::from(id), CM_LOCATE_DEVNODE_NORMAL) };
    if answer != CR_SUCCESS {
        return None;
    }
    loop {
        let (mut id, mut path) = ([0_u16; 260], [0_u16; 260]);
        // SAFETY: the array is as long as its slice says.
        unsafe { CM_Get_Device_IDW(device, &mut id, 0) };
        let id = HSTRING::from(text(&id));
        let present = CM_GET_DEVICE_INTERFACE_LIST_PRESENT;
        // SAFETY: as above, and the id ends with a zero.
        unsafe { CM_Get_Device_Interface_ListW(&XBOX_DRIVER, &id, &mut path, present) };
        let path = text(&path);
        if !path.is_empty() {
            return Some(path);
        }
        // SAFETY: the number is written where told, and the parent of the root is an error.
        if unsafe { CM_Get_Parent(&raw mut device, device, 0) } != CR_SUCCESS {
            return None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_xbox_pad_has_the_slot_its_light_shows() {
        let slots = [1, 2, 5, 6, 9, 10].map(slot_of);
        assert_eq!(slots, [None, Some(0), Some(3), Some(0), Some(3), None]);
    }

    #[test]
    fn only_a_pad_of_the_xbox_driver_has_one() {
        let path =
            |ids: &str| format!(r"\\?\hid#{ids}#8&1a2b&0&0000#{{4d1e55b2-f16f-11cf-88cb-001111000030}}");
        assert_eq!(
            device_id(&path("vid_045e&pid_02ff&ig_00")).unwrap(),
            r"hid\vid_045e&pid_02ff&ig_00\8&1a2b&0&0000"
        );
        assert_eq!(device_id(&path("vid_054c&pid_09cc")), None);
    }

    /// Asked of the real DirectInput, be it with no pad.
    #[test]
    fn every_joystick_has_a_number_and_a_path() {
        let listed = probe().unwrap();
        assert!(listed.windows(2).all(|pair| pair[0].number < pair[1].number));
        assert!(listed.iter().all(|it| it.path.starts_with(r"\\?\") || it.path.starts_with("XInput#")));
    }
}
