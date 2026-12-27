use std::ptr;
use std::slice;

use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, HANDLE};
use windows::Win32::NetworkManagement::WiFi::{
    WLAN_AVAILABLE_NETWORK, WLAN_AVAILABLE_NETWORK_CONNECTED, WLAN_AVAILABLE_NETWORK_LIST,
    WLAN_INTERFACE_INFO_LIST, WlanCloseHandle, WlanEnumInterfaces, WlanFreeMemory,
    WlanGetAvailableNetworkList, WlanOpenHandle, WlanScan,
};
use windows::core::GUID;

const CLIENT_VERSION: u32 = 2;
const DONE: u32 = 0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WifiNetwork {
    pub(crate) name: String,
    pub(crate) signal: u8,
    pub(crate) secured: bool,
    pub(crate) connected: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) enum NearbyNetworks {
    #[default]
    Searching,
    NeedsLocation,
    Unavailable,
    NoneInRange,
    Found(Vec<WifiNetwork>),
}

pub(crate) struct WifiClient(HANDLE);

impl WifiClient {
    pub(crate) fn open() -> Option<Self> {
        let mut version = 0;
        let mut client = HANDLE::default();
        // SAFETY: both out pointers belong to this frame.
        let opened =
            unsafe { WlanOpenHandle(CLIENT_VERSION, None, &raw mut version, &raw mut client) };
        (opened == DONE).then_some(Self(client))
    }

    pub(crate) fn scan(&self) {
        for adapter in self.adapters() {
            // SAFETY: the client is open and `adapter` outlives the call; the scan goes on alone.
            let _started = unsafe { WlanScan(self.0, &raw const adapter, None, None, None) };
        }
    }

    pub(crate) fn nearby(&self) -> NearbyNetworks {
        together(
            self.adapters()
                .iter()
                .map(|adapter| self.networks_of(adapter)),
        )
    }

    fn adapters(&self) -> Vec<GUID> {
        let mut list: *mut WLAN_INTERFACE_INFO_LIST = ptr::null_mut();
        // SAFETY: the client is open and `list` is a valid out pointer.
        let read = unsafe { WlanEnumInterfaces(self.0, None, &raw mut list) };
        if read != DONE || list.is_null() {
            return Vec::new();
        }
        // SAFETY: Windows filled in the list, whose first field is the number of items.
        let count = unsafe { (*list).dwNumberOfItems };
        // SAFETY: the items follow the header of the list.
        let first = unsafe { &raw const (*list).InterfaceInfo }.cast();
        // SAFETY: the list holds `count` items one after another until it is freed below.
        let adapters: &[windows::Win32::NetworkManagement::WiFi::WLAN_INTERFACE_INFO] =
            unsafe { slice::from_raw_parts(first, usize::try_from(count).unwrap_or_default()) };
        let ids = adapters
            .iter()
            .map(|adapter| adapter.InterfaceGuid)
            .collect();
        // SAFETY: the list was allocated by Windows and is not used afterwards.
        unsafe { WlanFreeMemory(list.cast()) };
        ids
    }

    fn networks_of(&self, adapter: &GUID) -> Result<Vec<WifiNetwork>, u32> {
        let mut list: *mut WLAN_AVAILABLE_NETWORK_LIST = ptr::null_mut();
        // SAFETY: the client is open, `adapter` outlives the call and `list` is an out pointer.
        let read = unsafe { WlanGetAvailableNetworkList(self.0, adapter, 0, None, &raw mut list) };
        if read != DONE || list.is_null() {
            return Err(read);
        }
        // SAFETY: Windows filled in the list, whose first field is the number of items.
        let count = unsafe { (*list).dwNumberOfItems };
        // SAFETY: the items follow the header of the list.
        let first = unsafe { &raw const (*list).Network }.cast();
        // SAFETY: the list holds `count` items one after another until it is freed below.
        let networks: &[WLAN_AVAILABLE_NETWORK] =
            unsafe { slice::from_raw_parts(first, usize::try_from(count).unwrap_or_default()) };
        let networks = networks.iter().filter_map(described).collect();
        // SAFETY: the list was allocated by Windows and is not used afterwards.
        unsafe { WlanFreeMemory(list.cast()) };
        Ok(networks)
    }
}

impl Drop for WifiClient {
    fn drop(&mut self) {
        // SAFETY: the client was opened by this value and is closed only here.
        unsafe { WlanCloseHandle(self.0, None) };
    }
}

fn together(answers: impl IntoIterator<Item = Result<Vec<WifiNetwork>, u32>>) -> NearbyNetworks {
    let mut found = Vec::new();
    let mut answered = false;
    for answer in answers {
        match answer {
            Ok(networks) => {
                answered = true;
                found.extend(networks);
            }
            Err(code) if code == ERROR_ACCESS_DENIED.0 => return NearbyNetworks::NeedsLocation,
            Err(_) => {}
        }
    }
    if !found.is_empty() {
        NearbyNetworks::Found(strongest_of_each(found))
    } else if answered {
        NearbyNetworks::NoneInRange
    } else {
        NearbyNetworks::Unavailable
    }
}

fn described(network: &WLAN_AVAILABLE_NETWORK) -> Option<WifiNetwork> {
    let length = usize::try_from(network.dot11Ssid.uSSIDLength).ok()?;
    let name = String::from_utf8_lossy(network.dot11Ssid.ucSSID.get(..length)?).into_owned();
    (!name.trim().is_empty()).then(|| WifiNetwork {
        name,
        signal: u8::try_from(network.wlanSignalQuality.min(100)).unwrap_or_default(),
        secured: network.bSecurityEnabled.as_bool(),
        connected: network.dwFlags & WLAN_AVAILABLE_NETWORK_CONNECTED != 0,
    })
}

fn strongest_of_each(mut networks: Vec<WifiNetwork>) -> Vec<WifiNetwork> {
    networks.sort_by(|first, second| {
        (second.connected, second.signal, &first.name).cmp(&(
            first.connected,
            first.signal,
            &second.name,
        ))
    });
    let mut kept: Vec<WifiNetwork> = Vec::new();
    for network in networks {
        if !kept
            .iter()
            .any(|known| (&known.name, known.secured) == (&network.name, network.secured))
        {
            kept.push(network);
        }
    }
    kept
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn network(name: &str, signal: u8) -> WifiNetwork {
        WifiNetwork {
            name: name.to_owned(),
            signal,
            secured: true,
            connected: false,
        }
    }

    #[test]
    fn each_network_appears_once_with_its_best_signal_and_the_current_one_first() {
        let current = WifiNetwork {
            connected: true,
            ..network("Home", 40)
        };
        let found = strongest_of_each(vec![
            network("Cafe", 70),
            network("Library", 90),
            network("Cafe", 95),
            network("Home", 60),
            current.clone(),
        ]);
        assert_eq!(
            found,
            [current, network("Cafe", 95), network("Library", 90)]
        );
    }

    #[test]
    fn an_open_network_is_not_taken_for_a_protected_one_with_its_name() {
        let open = WifiNetwork {
            secured: false,
            ..network("Guest", 60)
        };
        let found = strongest_of_each(vec![open.clone(), network("Guest", 80)]);
        assert_eq!(found, [network("Guest", 80), open]);
    }

    #[test]
    fn no_networks_and_no_answer_are_told_apart() {
        assert_eq!(together([Ok(Vec::new())]), NearbyNetworks::NoneInRange);
        assert_eq!(
            together([Err(1), Ok(Vec::new())]),
            NearbyNetworks::NoneInRange
        );
        assert_eq!(together([Err(1)]), NearbyNetworks::Unavailable);
        assert_eq!(together([]), NearbyNetworks::Unavailable);
        assert_eq!(
            together([Err(ERROR_ACCESS_DENIED.0)]),
            NearbyNetworks::NeedsLocation
        );
    }

    #[test]
    fn a_hidden_network_has_no_row() {
        assert_eq!(described(&WLAN_AVAILABLE_NETWORK::default()), None);
        let mut named = WLAN_AVAILABLE_NETWORK::default();
        named.dot11Ssid.uSSIDLength = 4;
        named.dot11Ssid.ucSSID[..4].copy_from_slice(b"Home");
        named.wlanSignalQuality = 80;
        assert_eq!(
            described(&named),
            Some(WifiNetwork {
                secured: false,
                ..network("Home", 80)
            })
        );
    }
}
