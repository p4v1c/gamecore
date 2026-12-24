//! "Private network" of the Windows settings, through WMI. The rules of our firewall only open that one.

use windows::Win32::System::Variant::VARIANT;

use crate::{
    Result,
    windows::wmi::{get, query, text},
};

/// `NetworkCategory`.
const PUBLIC: i32 = 0;
const PRIVATE: i32 = 1;

/// The name of the network the adapter is on. `None`: it was not public. Needs the rights of an administrator.
pub fn make_private(adapter: &str) -> Result<Option<String>> {
    let networks = query(r"root\StandardCimv2", "SELECT * FROM MSFT_NetConnectionProfile")?;
    let is_public =
        |network: &_| get(network, "NetworkCategory").and_then(|it| i32::try_from(&it).ok()) == Some(PUBLIC);
    let network =
        networks.rows.iter().find(|network| is_public(network) && text(network, "InterfaceAlias") == adapter);
    let Some(network) = network else { return Ok(None) };
    networks.write(network, "NetworkCategory", VARIANT::from(PRIVATE))?;
    Ok(Some(text(network, "Name")))
}
