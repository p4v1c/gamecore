//! Windows: the USB devices that are plugged in, from the configuration manager.

use std::collections::HashMap;

use windows::{
    Win32::{
        Devices::{
            DeviceAndDriverInstallation::{
                CM_GETIDLIST_FILTER_ENUMERATOR, CM_GETIDLIST_FILTER_PRESENT, CM_Get_DevNode_PropertyW,
                CM_Get_Device_ID_List_SizeW, CM_Get_Device_ID_ListW, CM_LOCATE_DEVNODE_NORMAL,
                CM_Locate_DevNodeW, CONFIGRET, CR_BUFFER_SMALL, CR_SUCCESS,
            },
            Properties::{DEVPROP_TYPE_STRING, DEVPROPTYPE},
        },
        Foundation::DEVPROPKEY,
    },
    core::{GUID, HSTRING, PCWSTR, w},
};

use crate::{Error, Result, Usb};

/// `DEVPKEY_NAME` of `devpkey.h`: the name the device manager shows.
static NAME: DEVPROPKEY =
    DEVPROPKEY { fmtid: GUID::from_u128(0xb725f130_47ef_101a_a5f1_02608c9eebac), pid: 10 };

#[derive(Default)]
pub struct WindowsUsb;

impl Usb for WindowsUsb {
    fn inventory(&self) -> Result<HashMap<String, String>> {
        Ok(by_ids(instances()?.into_iter().map(|instance| {
            let name = name_of(&instance).unwrap_or_default();
            (instance, name)
        })))
    }

    /// Windows tells every program by itself.
    fn announce_again(&self) -> Result<()> {
        Ok(())
    }
}

/// `USB\VID_057E&PID_0337\...`. The interfaces of a device carry its ids too, and are one device with it.
fn by_ids(devices: impl Iterator<Item = (String, String)>) -> HashMap<String, String> {
    let mut found = HashMap::<String, String>::new();
    for (instance, name) in devices {
        let Some(ids) = ids_of(&instance) else { continue };
        let known = found.entry(ids).or_default();
        if known.is_empty() {
            *known = name;
        }
    }
    found
}

fn ids_of(instance: &str) -> Option<String> {
    let instance = instance.to_ascii_lowercase();
    let (vendor, rest) = instance.strip_prefix(r"usb\vid_")?.split_once("&pid_")?;
    let product = rest.get(..4)?;
    let is_id = |id: &str| id.len() == 4 && id.bytes().all(|byte| byte.is_ascii_hexdigit());
    (is_id(vendor) && is_id(product)).then(|| format!("{vendor}:{product}"))
}

fn instances() -> Result<Vec<String>> {
    let wanted = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
    // A device plugged in between the two questions makes the list longer.
    for _ in 0..3 {
        let mut length = 0;
        // SAFETY: the filter is a constant; the length is written where told.
        let answer = unsafe { CM_Get_Device_ID_List_SizeW(&raw mut length, w!("USB"), wanted) };
        checked(answer)?;
        let mut list = vec![0; length as usize];
        // SAFETY: the filter is a constant, and the list is as long as its slice says.
        let answer = unsafe { CM_Get_Device_ID_ListW(w!("USB"), &mut list, wanted) };
        if answer != CR_BUFFER_SMALL {
            checked(answer)?;
            let texts = list.split(|unit| *unit == 0).filter(|text| !text.is_empty());
            return Ok(texts.map(String::from_utf16_lossy).collect());
        }
    }
    Err(Error::other("the list of USB devices keeps changing"))
}

fn name_of(instance: &str) -> Option<String> {
    let instance = HSTRING::from(instance);
    let mut node = 0;
    // SAFETY: the id ends with a zero and outlives the call.
    let answer =
        unsafe { CM_Locate_DevNodeW(&raw mut node, PCWSTR(instance.as_ptr()), CM_LOCATE_DEVNODE_NORMAL) };
    checked(answer).ok()?;
    let mut text = [0_u16; 512];
    let mut size = size_of_val(&text) as u32;
    let mut kind = DEVPROPTYPE::default();
    // SAFETY: `text` has the size given, in bytes; the key is a constant.
    let answer = unsafe {
        CM_Get_DevNode_PropertyW(
            node,
            &raw const NAME,
            &raw mut kind,
            Some(text.as_mut_ptr().cast()),
            &raw mut size,
            0,
        )
    };
    checked(answer).ok()?;
    let text = text.split(|unit| *unit == 0).next()?;
    (kind == DEVPROP_TYPE_STRING).then(|| String::from_utf16_lossy(text))
}

fn checked(answer: CONFIGRET) -> Result<()> {
    if answer == CR_SUCCESS { Ok(()) } else { Err(Error::other(format!("USB: code {}", answer.0))) }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 08 R84
    #[test]
    fn a_device_and_its_interfaces_are_one() {
        let devices = [
            (r"USB\VID_057E&PID_0337&MI_00\6&1", ""),
            (r"USB\VID_057E&PID_0337\5&1", "Invented Adapter"),
            (r"USB\VID_057E&PID_0337&MI_01\6&2", "An interface"),
            (r"USB\ROOT_HUB30\4&1", "A hub"),
            (r"USB\VID_05&PID_1\4&1", "Not an id"),
        ];
        let found = by_ids(devices.into_iter().map(|(id, name)| (id.to_owned(), name.to_owned())));
        assert_eq!(found, HashMap::from([("057e:0337".to_owned(), "Invented Adapter".to_owned())]));
    }

    #[test]
    fn this_pc_can_be_asked() {
        WindowsUsb.inventory().unwrap();
    }
}
