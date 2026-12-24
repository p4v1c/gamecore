//! The network adapters, their addresses, and which of them are real.

use std::net::{IpAddr, Ipv4Addr};

use windows::Win32::{
    Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_SUCCESS},
    NetworkManagement::{
        IpHelper::{
            GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_MULTICAST, GetAdaptersAddresses,
            GetIfEntry2, IP_ADAPTER_ADDRESSES_LH, MIB_IF_ROW2,
        },
        Ndis::{MediaConnectStateConnected, NdisPhysicalMedium802_3, NdisPhysicalMediumNative802_11},
    },
    Networking::WinSock::{AF_INET, AF_UNSPEC, SOCKADDR_IN, SOCKET_ADDRESS},
};

use crate::{Adapter, AdapterKind, Error, Result};

/// `HardwareInterface`, the first bit of `InterfaceAndOperStatusFlags`: not a VPN, not a virtual switch.
const IS_HARDWARE: u8 = 1;

pub fn is_joined_wifi(adapter: &Adapter) -> bool {
    adapter.kind == AdapterKind::Wifi && adapter.is_connected
}

pub fn list() -> Result<Vec<Adapter>> {
    let buffer = ask()?;
    let mut next = buffer.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
    let mut adapters = Vec::new();
    // SAFETY: Windows wrote a list of these in `buffer`, aligned for them, and its last one points nowhere.
    while let Some(entry) = unsafe { next.as_ref() } {
        adapters.push(read(entry));
        next = entry.Next;
    }
    Ok(adapters)
}

/// In words of 8 bytes, as the entries want.
fn ask() -> Result<Vec<u64>> {
    let flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST;
    // What the documentation of Windows starts with.
    let mut size: u32 = 15_000;
    for _ in 0..3 {
        let mut buffer = vec![0_u64; (size as usize).div_ceil(size_of::<u64>())];
        let place = buffer.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        // SAFETY: the buffer has at least the size given.
        let answer =
            unsafe { GetAdaptersAddresses(AF_UNSPEC.0.into(), flags, None, Some(place), &raw mut size) };
        if answer == ERROR_SUCCESS.0 {
            return Ok(buffer);
        }
        if answer != ERROR_BUFFER_OVERFLOW.0 {
            return Err(std::io::Error::from_raw_os_error(answer as i32).into());
        }
    }
    Err(Error::other("the list of network adapters keeps changing"))
}

fn read(entry: &IP_ADAPTER_ADDRESSES_LH) -> Adapter {
    let mut row = MIB_IF_ROW2 { InterfaceLuid: entry.Luid, ..Default::default() };
    // SAFETY: `row` says which adapter it is about, and is filled.
    let is_known = unsafe { GetIfEntry2(&raw mut row) } == ERROR_SUCCESS;
    let is_real = is_known && row.InterfaceAndOperStatusFlags._bitfield & IS_HARDWARE != 0;
    let kind = match row.PhysicalMediumType {
        medium if is_real && medium == NdisPhysicalMediumNative802_11 => AdapterKind::Wifi,
        medium if is_real && medium == NdisPhysicalMedium802_3 => AdapterKind::Wired,
        _ => AdapterKind::Virtual,
    };
    // SAFETY: the three lists belong to the entry, and end with one that points nowhere.
    let addresses = unsafe { chain(entry.FirstUnicastAddress, |it| (it.Next, it.Address)) };
    // SAFETY: as above.
    let gateways = unsafe { chain(entry.FirstGatewayAddress, |it| (it.Next, it.Address)) };
    // SAFETY: as above.
    let dns = unsafe { chain(entry.FirstDnsServerAddress, |it| (it.Next, it.Address)) };
    let mac = entry.PhysicalAddress.iter().take(entry.PhysicalAddressLength as usize);
    Adapter {
        // SAFETY: a text of the entry, which ends with a zero.
        name: unsafe { entry.FriendlyName.to_string() }.unwrap_or_default(),
        kind,
        is_connected: is_known && row.MediaConnectState == MediaConnectStateConnected,
        addresses,
        gateway: gateways.first().copied(),
        dns,
        mac: mac.map(|byte| format!("{byte:02X}")).collect::<Vec<_>>().join(":"),
        ssid: None,
    }
}

/// The IPv4 addresses of one of the lists of Windows.
///
/// # Safety
/// `next` and what `read` gives point to an entry that lives, or nowhere.
unsafe fn chain<T>(mut next: *const T, read: impl Fn(&T) -> (*mut T, SOCKET_ADDRESS)) -> Vec<IpAddr> {
    let mut found = Vec::new();
    // SAFETY: by the promise of the caller.
    while let Some(entry) = unsafe { next.as_ref() } {
        let (after, address) = read(entry);
        // SAFETY: the address belongs to the entry.
        found.extend(unsafe { ipv4(&address) });
        next = after;
    }
    found
}

/// # Safety
/// `address` points to a socket address of the length it says, or nowhere.
unsafe fn ipv4(address: &SOCKET_ADDRESS) -> Option<IpAddr> {
    // SAFETY: every kind of address starts with its family.
    let family = unsafe { address.lpSockaddr.as_ref() }?.sa_family;
    if family != AF_INET || (address.iSockaddrLength as usize) < size_of::<SOCKADDR_IN>() {
        return None;
    }
    // SAFETY: the family says that it is one of these, and it is long enough.
    let address = unsafe { address.lpSockaddr.cast::<SOCKADDR_IN>().read_unaligned() };
    // SAFETY: four bytes, whichever way the union is read.
    let number = unsafe { address.sin_addr.S_un.S_addr };
    // In the order of the network.
    Some(Ipv4Addr::from(u32::from_be(number)).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_pc_can_be_asked() {
        for adapter in list().unwrap() {
            assert!(!adapter.name.is_empty());
        }
    }
}
