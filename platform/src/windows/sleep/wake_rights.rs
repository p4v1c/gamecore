//! "Allow this device to wake the computer", for the radios and the pads, through WMI.
//!
//! Windows takes that right from the Bluetooth radio of many PCs, and then no pad wakes them. Only a server
//! with every right may read it; to another, WMI lists nothing. Keyboards and mice keep what they have.

use std::{collections::HashMap, sync::LazyLock};

use regex::Regex;
use windows::{
    Win32::System::{
        Com::{
            CLSCTX_INPROC_SERVER, CoCreateInstance, CoSetProxyBlanket, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
        },
        Variant::VARIANT,
        Wmi::{
            IWbemClassObject, IWbemLocator, IWbemServices, WBEM_FLAG_FORWARD_ONLY,
            WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_GENERIC_FLAG_TYPE, WbemLocator,
        },
    },
    core::{BSTR, HSTRING, PCWSTR},
};

use super::refused;
use crate::{Error, Result, WakePad, windows::com};

/// `rpcdce.h`.
const RPC_C_AUTHN_WINNT: u32 = 10;
const RPC_C_AUTHZ_NONE: u32 = 0;

/// Per answer of WMI, in milliseconds: a provider of a driver can hang.
const LIMIT: i32 = 10_000;

pub fn allow(pads: &[WakePad]) -> Result<()> {
    let devices = query(r"root\wmi", "SELECT * FROM MSPower_DeviceWakeEnable")?;
    if devices.rows.is_empty() {
        return Err(Error::Denied);
    }
    let classes: HashMap<String, String> =
        query(r"root\cimv2", "SELECT DeviceID, PNPClass FROM Win32_PnPEntity")?
            .rows
            .iter()
            .map(|row| (text(row, "DeviceID").to_uppercase(), text(row, "PNPClass")))
            .collect();
    for row in &devices.rows {
        let name = text(row, "InstanceName");
        let instance = instance_of(&name).to_uppercase();
        let class = classes.get(&instance).map_or("", String::as_str);
        if get(row, "Enable").is_some_and(|value| bool::try_from(&value).unwrap_or(false))
            || !may_wake(&instance, class, pads)
        {
            continue;
        }
        // One that refuses does not stop the others.
        match enable(&devices.service, row) {
            Ok(()) => log::info!("{class} {name} may now wake the PC"),
            Err(error) => log::warn!("{class} {name} may not wake the PC: {error}"),
        }
    }
    Ok(())
}

/// The name WMI gives is the one of the device and `_0`.
fn instance_of(name: &str) -> &str {
    match name.rsplit_once('_') {
        Some((device, number)) if !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit()) => {
            device
        }
        _ => name,
    }
}

/// `instance` in upper case. Every Bluetooth radio, the pads that came through one, and the wired pads.
fn may_wake(instance: &str, class: &str, pads: &[WakePad]) -> bool {
    // "...&0&0200000000AA_C00000000".
    static ADDRESS: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(r"&([0-9A-F]{12})(?:_[0-9A-F]+)?$").ok());
    // Not one of its interfaces, which have &MI_00 before the last part.
    static USB: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(r"^USB\\VID_([0-9A-F]{4})&PID_([0-9A-F]{4})\\").ok());

    let starts_with = |heads: [&str; 2]| heads.iter().any(|head| instance.starts_with(head));
    if class == "Bluetooth" && starts_with([r"USB\", r"PCI\"]) {
        return true;
    }
    if starts_with([r"BTHENUM\", r"BTHLE\"]) {
        let Some(found) = ADDRESS.as_ref().and_then(|address| address.captures(instance)) else {
            return false;
        };
        let addresses = pads.iter().filter_map(|pad| pad.address.as_deref());
        return addresses.into_iter().any(|address| address.replace(':', "").eq_ignore_ascii_case(&found[1]));
    }
    let Some(ids) = USB.as_ref().and_then(|usb| usb.captures(instance)) else { return false };
    pads.iter()
        .filter(|pad| pad.is_wired)
        .any(|pad| ids[1] == format!("{:04X}", pad.vendor) && ids[2] == format!("{:04X}", pad.product))
}

struct Rows {
    service: IWbemServices,
    rows: Vec<IWbemClassObject>,
}

fn query(namespace: &str, question: &str) -> Result<Rows> {
    com::ensure();
    // SAFETY: COM is set up on this thread, and the class makes the interface asked for.
    let locator: IWbemLocator =
        unsafe { CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER) }.map_err(refused)?;
    let (place, none) = (BSTR::from(namespace), BSTR::new());
    // SAFETY: the texts outlive the call; empty ones mean this PC and this account.
    let service =
        unsafe { locator.ConnectServer(&place, &none, &none, &none, 0, &none, None) }.map_err(refused)?;
    // SAFETY: `service` is a live proxy; WMI answers nobody that does not lend it its identity.
    unsafe {
        CoSetProxyBlanket(
            &service,
            RPC_C_AUTHN_WINNT,
            RPC_C_AUTHZ_NONE,
            None,
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        )
    }
    .map_err(refused)?;
    let flags = WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY;
    let (language, question) = (BSTR::from("WQL"), BSTR::from(question));
    // SAFETY: `service` is live and the texts outlive the call.
    let found = unsafe { service.ExecQuery(&language, &question, flags, None) }.map_err(refused)?;
    let mut rows = Vec::new();
    loop {
        let (mut row, mut count) = ([None], 0);
        // SAFETY: `found` is live; one place is given for one row.
        let answer = unsafe { found.Next(LIMIT, &mut row, &raw mut count) };
        answer.ok().map_err(refused)?;
        match row {
            [Some(row)] => rows.push(row),
            // The end, or the time is over: WMI says which by a success code that is not 0.
            [None] if answer.0 == TIMED_OUT => return Err(Error::TimedOut),
            [None] => return Ok(Rows { service, rows }),
        }
    }
}

/// `WBEM_S_TIMEDOUT`.
const TIMED_OUT: i32 = 0x0004_0004;

fn get(row: &IWbemClassObject, name: &str) -> Option<VARIANT> {
    let name = HSTRING::from(name);
    let mut value = VARIANT::default();
    // SAFETY: `row` is live; the name ends with a zero and `value` receives what we then own.
    unsafe { row.Get(PCWSTR(name.as_ptr()), 0, &raw mut value, None, None) }.ok()?;
    Some(value)
}

fn text(row: &IWbemClassObject, name: &str) -> String {
    let text = get(row, name).and_then(|value| BSTR::try_from(&value).ok()).unwrap_or_default();
    String::from_utf16_lossy(&text)
}

fn enable(service: &IWbemServices, row: &IWbemClassObject) -> Result<()> {
    let (name, value) = (HSTRING::from("Enable"), VARIANT::from(true));
    // SAFETY: `row` is live; the name and the value outlive the call. 0: the type stays.
    unsafe { row.Put(PCWSTR(name.as_ptr()), 0, &raw const value, 0) }.map_err(refused)?;
    // SAFETY: `service` is the one that gave the row. 0: write it, whether it is new or not.
    unsafe { service.PutInstance(row, WBEM_GENERIC_FLAG_TYPE(0), None, None) }.map_err(refused)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pads() -> [WakePad; 2] {
        let address = Some("02:00:00:00:00:aa".to_owned());
        [
            WakePad { address, is_wired: false, vendor: 0x054c, product: 0x0ce6 },
            WakePad { address: None, is_wired: true, vendor: 0x045e, product: 0x0b12 },
        ]
    }

    // spec 08 R56
    #[test]
    fn radios_and_pads_may_wake_and_nothing_else() {
        let allowed = |instance: &str, class: &str| may_wake(instance, class, &pads());
        assert!(allowed(r"USB\VID_8087&PID_0029\5&1", "Bluetooth"));
        assert!(!allowed(r"BTH\MS_BTHBRB\6&1", "Bluetooth"));
        assert!(allowed(r"BTHENUM\DEV_0200000000AA\7&2&0&0200000000AA_C00000000", "Bluetooth"));
        assert!(!allowed(r"BTHENUM\DEV_0200000000BB\7&2&0&0200000000BB_C00000000", "Bluetooth"));
        assert!(allowed(r"USB\VID_045E&PID_0B12\3032", "XnaComposite"));
        assert!(!allowed(r"USB\VID_045E&PID_0B12&MI_00\6&1", "HIDClass"));
        assert!(!allowed(r"USB\VID_054C&PID_0CE6\5&2", "USB"));
        assert!(!allowed(r"HID\VID_046D&PID_C52B\7&3", "Keyboard"));
    }

    // spec 08 R56
    #[test]
    fn the_device_is_the_name_without_its_number() {
        assert_eq!(instance_of(r"USB\VID_045E&PID_0B12\3032_0"), r"USB\VID_045E&PID_0B12\3032");
        assert_eq!(instance_of(r"USB\ROOT_HUB30\4&1"), r"USB\ROOT_HUB30\4&1");
    }
}
