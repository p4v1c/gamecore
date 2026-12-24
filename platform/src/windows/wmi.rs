//! Questions to WMI, and one value written in a row of its answer. Everything here blocks.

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

use super::com;
use crate::{Error, Result};

/// `rpcdce.h`.
const RPC_C_AUTHN_WINNT: u32 = 10;
const RPC_C_AUTHZ_NONE: u32 = 0;
/// Per answer, in milliseconds: a provider of a driver can hang.
const LIMIT: i32 = 10_000;
/// `WBEM_S_TIMEDOUT`.
const TIMED_OUT: i32 = 0x0004_0004;

pub struct Rows {
    service: IWbemServices,
    pub rows: Vec<IWbemClassObject>,
}

/// Every row, or an error: half a list would pass for the whole. Blocks.
pub fn query(namespace: &str, question: &str) -> Result<Rows> {
    com::ensure();
    // SAFETY: COM is set up on this thread, and the class makes the interface asked for.
    let locator: IWbemLocator =
        unsafe { CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER) }.map_err(failed)?;
    let (place, none) = (BSTR::from(namespace), BSTR::new());
    // SAFETY: the texts outlive the call; empty ones mean this PC and this account.
    let service =
        unsafe { locator.ConnectServer(&place, &none, &none, &none, 0, &none, None) }.map_err(failed)?;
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
    .map_err(failed)?;
    let flags = WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY;
    let (language, question) = (BSTR::from("WQL"), BSTR::from(question));
    // SAFETY: `service` is live and the texts outlive the call.
    let found = unsafe { service.ExecQuery(&language, &question, flags, None) }.map_err(failed)?;
    let mut rows = Vec::new();
    loop {
        let (mut row, mut count) = ([None], 0);
        // SAFETY: `found` is live; one place is given for one row.
        let answer = unsafe { found.Next(LIMIT, &mut row, &raw mut count) };
        answer.ok().map_err(failed)?;
        match row {
            [Some(row)] => rows.push(row),
            // The end, or the time is over: WMI says which by a success code that is not 0.
            [None] if answer.0 == TIMED_OUT => return Err(Error::TimedOut),
            [None] => return Ok(Rows { service, rows }),
        }
    }
}

pub fn get(row: &IWbemClassObject, name: &str) -> Option<VARIANT> {
    let name = HSTRING::from(name);
    let mut value = VARIANT::default();
    // SAFETY: `row` is live; the name ends with a zero and `value` receives what we then own.
    unsafe { row.Get(PCWSTR(name.as_ptr()), 0, &raw mut value, None, None) }.ok()?;
    Some(value)
}

pub fn text(row: &IWbemClassObject, name: &str) -> String {
    let text = get(row, name).and_then(|value| BSTR::try_from(&value).ok()).unwrap_or_default();
    String::from_utf16_lossy(&text)
}

impl Rows {
    pub fn write(&self, row: &IWbemClassObject, name: &str, value: VARIANT) -> Result<()> {
        let name = HSTRING::from(name);
        // SAFETY: `row` is live; the name and the value outlive the call. 0: the type stays.
        unsafe { row.Put(PCWSTR(name.as_ptr()), 0, &raw const value, 0) }.map_err(failed)?;
        // SAFETY: `service` is the one that gave the row. 0: write it, whether it is new or not.
        unsafe { self.service.PutInstance(row, WBEM_GENERIC_FLAG_TYPE(0), None, None) }.map_err(failed)
    }
}

fn failed(error: windows::core::Error) -> Error {
    Error::other(error.message())
}
