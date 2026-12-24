//! Questions to WMI, whose answers are the same in every language of Windows.

use anyhow::{Context, Result};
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

/// `rpcdce.h`.
const RPC_C_AUTHN_WINNT: u32 = 10;
const RPC_C_AUTHZ_NONE: u32 = 0;
/// Per answer, in milliseconds.
const LIMIT: i32 = 30_000;

pub struct Row {
    service: IWbemServices,
    object: IWbemClassObject,
}

/// `place`: `root\cimv2`, for one.
pub fn rows(place: &str, question: &str) -> Result<Vec<Row>> {
    let failed = || format!("Windows does not answer: {question}");
    let service = service(place).with_context(failed)?;
    let flags = WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY;
    let (language, question) = (BSTR::from("WQL"), BSTR::from(question));
    // SAFETY: `service` is live and the texts outlive the call.
    let found = unsafe { service.ExecQuery(&language, &question, flags, None) }.with_context(failed)?;
    let mut rows = Vec::new();
    loop {
        let (mut row, mut count) = ([None], 0);
        // SAFETY: `found` is live; one place is given for one row.
        unsafe { found.Next(LIMIT, &mut row, &raw mut count) }.ok().with_context(failed)?;
        let [Some(object)] = row else { return Ok(rows) };
        rows.push(Row { service: service.clone(), object });
    }
}

fn service(place: &str) -> windows::core::Result<IWbemServices> {
    super::ensure_com();
    // SAFETY: COM is set up on this thread, and the class makes the interface asked for.
    let locator: IWbemLocator = unsafe { CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER) }?;
    let (place, none) = (BSTR::from(place), BSTR::new());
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

impl Row {
    fn get(&self, name: &str) -> Option<VARIANT> {
        let name = HSTRING::from(name);
        let mut value = VARIANT::default();
        // SAFETY: the row is live; the name ends with a zero and `value` receives what we then own.
        unsafe { self.object.Get(PCWSTR(name.as_ptr()), 0, &raw mut value, None, None) }.ok()?;
        Some(value)
    }

    pub fn text(&self, name: &str) -> String {
        let text = self.get(name).and_then(|value| BSTR::try_from(&value).ok()).unwrap_or_default();
        String::from_utf16_lossy(&text)
    }

    pub fn number(&self, name: &str) -> Option<i32> {
        i32::try_from(&self.get(name)?).ok()
    }

    pub fn is(&self, name: &str) -> Option<bool> {
        bool::try_from(&self.get(name)?).ok()
    }

    /// Writes one value of the row, then the row.
    pub fn set(&self, name: &str, value: impl Into<VARIANT>) -> Result<()> {
        let (name, value) = (HSTRING::from(name), value.into());
        // SAFETY: the row is live; the name and the value outlive the call. 0: the type stays.
        unsafe { self.object.Put(PCWSTR(name.as_ptr()), 0, &raw const value, 0) }?;
        // SAFETY: the service is the one that gave the row. 0: write it, whether it is new or not.
        unsafe { self.service.PutInstance(&self.object, WBEM_GENERIC_FLAG_TYPE(0), None, None) }?;
        Ok(())
    }
}
