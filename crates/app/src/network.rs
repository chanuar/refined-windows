use windows::Win32::NetworkManagement::IpHelper::{
    GetBestInterface, GetIfEntry2, GetNetworkConnectivityHint, IF_TYPE_IEEE80211, MIB_IF_ROW2,
};
use windows::Win32::Networking::WinSock::{
    NL_NETWORK_CONNECTIVITY_HINT, NetworkConnectivityLevelHintConstrainedInternetAccess,
    NetworkConnectivityLevelHintInternetAccess,
};

const PUBLIC_ADDRESS: u32 = u32::from_ne_bytes([1, 1, 1, 1]);
const NO_ERROR: u32 = 0;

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
        if route_is_wireless() {
            Self::Wireless
        } else {
            Self::Wired
        }
    }
}

fn route_is_wireless() -> bool {
    let mut index = 0;
    // SAFETY: `index` is a valid out pointer; the call only looks up the routing table.
    if unsafe { GetBestInterface(PUBLIC_ADDRESS, &raw mut index) } != NO_ERROR {
        return false;
    }
    let mut row = MIB_IF_ROW2 {
        InterfaceIndex: index,
        ..Default::default()
    };
    // SAFETY: `row` is owned by this frame and names the interface to read.
    unsafe { GetIfEntry2(&raw mut row) }.is_ok() && row.Type == IF_TYPE_IEEE80211
}
