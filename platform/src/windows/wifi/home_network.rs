//! "Private network" of the Windows settings, through WMI. The rules of our firewall only open that one.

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

use super::words;
use crate::{Result, windows::com};

/// `rpcdce.h`.
const RPC_C_AUTHN_WINNT: u32 = 10;
const RPC_C_AUTHZ_NONE: u32 = 0;
/// Per answer of WMI, in milliseconds.
const LIMIT: i32 = 10_000;

/// `NetworkCategory`.
const PUBLIC: i32 = 0;
const PRIVATE: i32 = 1;

/// The name of the network the adapter is on. `None`: it was not public. Needs the rights of an administrator.
pub fn make_private(adapter: &str) -> Result<Option<String>> {
    let service = service().map_err(words)?;
    let flags = WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY;
    let (language, question) = (BSTR::from("WQL"), BSTR::from("SELECT * FROM MSFT_NetConnectionProfile"));
    // SAFETY: `service` is live and the texts outlive the call.
    let found = unsafe { service.ExecQuery(&language, &question, flags, None) }.map_err(words)?;
    loop {
        let (mut row, mut count) = ([None], 0);
        // SAFETY: `found` is live; one place is given for one row.
        unsafe { found.Next(LIMIT, &mut row, &raw mut count) }.ok().map_err(words)?;
        let [Some(network)] = row else { return Ok(None) };
        let is_public =
            get(&network, "NetworkCategory").and_then(|it| i32::try_from(&it).ok()) == Some(PUBLIC);
        if is_public && text(&network, "InterfaceAlias") == adapter {
            change(&service, &network).map_err(words)?;
            return Ok(Some(text(&network, "Name")));
        }
    }
}

fn service() -> windows::core::Result<IWbemServices> {
    com::ensure();
    // SAFETY: COM is set up on this thread, and the class makes the interface asked for.
    let locator: IWbemLocator = unsafe { CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER) }?;
    let (place, none) = (BSTR::from(r"root\StandardCimv2"), BSTR::new());
    // SAFETY: the texts outlive the call; empty ones mean this PC and this account.
    let service = unsafe { locator.ConnectServer(&place, &none, &none, &none, 0, &none, None) }?;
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
    }?;
    Ok(service)
}

fn change(service: &IWbemServices, network: &IWbemClassObject) -> windows::core::Result<()> {
    let (name, value) = (HSTRING::from("NetworkCategory"), VARIANT::from(PRIVATE));
    // SAFETY: `network` is live; the name and the value outlive the call. 0: the type stays.
    unsafe { network.Put(PCWSTR(name.as_ptr()), 0, &raw const value, 0) }?;
    // SAFETY: `service` is the one that gave the row. 0: write it, whether it is new or not.
    unsafe { service.PutInstance(network, WBEM_GENERIC_FLAG_TYPE(0), None, None) }
}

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
