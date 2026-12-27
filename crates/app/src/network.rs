use windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetBestInterface, GetIfEntry2, GetIfTable2, GetNetworkConnectivityHint,
    IF_TYPE_IEEE80211, MIB_IF_ROW2,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::{
    NL_NETWORK_CONNECTIVITY_HINT, NetworkConnectivityLevelHintConstrainedInternetAccess,
    NetworkConnectivityLevelHintInternetAccess,
};

const PUBLIC_ADDRESS: u32 = u32::from_ne_bytes([1, 1, 1, 1]);
const NO_ERROR: u32 = 0;
const HARDWARE_INTERFACE: u8 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Network {
    Offline,
    Wired,
    Wireless,
}

impl Network {
    pub(crate) fn current() -> Self {
        let mut hint = NL_NETWORK_CONNECTIVITY_HINT::default();
        // SAFETY: `hint` is a valid out pointer owned by this frame.
        let read = unsafe { GetNetworkConnectivityHint(&raw mut hint) };
        let online = read.is_ok()
            && (hint.ConnectivityLevel == NetworkConnectivityLevelHintInternetAccess
                || hint.ConnectivityLevel == NetworkConnectivityLevelHintConstrainedInternetAccess);
        if !online {
            return Self::Offline;
        }
        route().map_or(Self::Wired, |route| behind(route, connected_adapters))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Adapter {
    is_physical: bool,
    is_wireless: bool,
}

/// A VPN has its own virtual adapter, but its data still leaves through a real one.
fn behind(route: Adapter, adapters: impl FnOnce() -> Vec<Adapter>) -> Network {
    let wireless = if route.is_physical || route.is_wireless {
        route.is_wireless
    } else {
        let mut physical = adapters().into_iter().filter(|adapter| adapter.is_physical);
        physical
            .next()
            .is_some_and(|first| first.is_wireless && physical.all(|adapter| adapter.is_wireless))
    };
    if wireless {
        Network::Wireless
    } else {
        Network::Wired
    }
}

fn route() -> Option<Adapter> {
    let mut index = 0;
    // SAFETY: `index` is a valid out pointer; the call only looks up the routing table.
    if unsafe { GetBestInterface(PUBLIC_ADDRESS, &raw mut index) } != NO_ERROR {
        return None;
    }
    let mut row = MIB_IF_ROW2 {
        InterfaceIndex: index,
        ..Default::default()
    };
    // SAFETY: `row` is owned by this frame and names the interface to read.
    unsafe { GetIfEntry2(&raw mut row) }
        .is_ok()
        .then(|| adapter(&row))
}

fn adapter(row: &MIB_IF_ROW2) -> Adapter {
    Adapter {
        is_physical: row.InterfaceAndOperStatusFlags._bitfield & HARDWARE_INTERFACE != 0,
        is_wireless: row.Type == IF_TYPE_IEEE80211,
    }
}

fn connected_adapters() -> Vec<Adapter> {
    let mut table = std::ptr::null_mut();
    // SAFETY: `table` is a valid out pointer; Windows allocates the table it gives back.
    if unsafe { GetIfTable2(&raw mut table) }.is_err() || table.is_null() {
        return Vec::new();
    }
    // SAFETY: the call above succeeded, so `table` points to a filled table.
    let count = unsafe { (*table).NumEntries };
    // SAFETY: as above; only the address of the first row is taken.
    let first = unsafe { &raw const (*table).Table }.cast::<MIB_IF_ROW2>();
    let count = usize::try_from(count).unwrap_or_default();
    // SAFETY: the table holds `count` rows in a row and lives until it is freed below.
    let rows = unsafe { std::slice::from_raw_parts(first, count) };
    let adapters = rows
        .iter()
        .filter(|row| row.OperStatus == IfOperStatusUp)
        .map(adapter)
        .collect();
    // SAFETY: the table came from GetIfTable2 and no row is used after this.
    unsafe { FreeMibTable(table.cast()) };
    adapters
}

#[cfg(test)]
mod tests {
    use super::*;

    const CABLE: Adapter = Adapter {
        is_physical: true,
        is_wireless: false,
    };
    const WIFI: Adapter = Adapter {
        is_physical: true,
        is_wireless: true,
    };
    const VPN: Adapter = Adapter {
        is_physical: false,
        is_wireless: false,
    };

    #[test]
    fn a_vpn_shows_the_connection_it_goes_over() {
        assert_eq!(behind(VPN, || vec![VPN, WIFI]), Network::Wireless);
        assert_eq!(behind(VPN, || vec![VPN, CABLE]), Network::Wired);
        assert_eq!(behind(VPN, || vec![WIFI, CABLE]), Network::Wired);
        assert_eq!(behind(VPN, || vec![VPN]), Network::Wired);
    }

    #[test]
    fn a_direct_route_says_it_all() {
        let not_asked = || -> Vec<Adapter> { panic!("the route is enough") };
        assert_eq!(behind(WIFI, not_asked), Network::Wireless);
        assert_eq!(behind(CABLE, not_asked), Network::Wired);
    }
}
