use std::ptr;
use std::slice;
use std::sync::Arc;

use refined_windows_core::connections::NetworkId;
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, HANDLE};
use windows::Win32::NetworkManagement::WiFi::{
    DOT11_AUTH_ALGO_80211_OPEN, DOT11_AUTH_ALGO_OWE, DOT11_AUTH_ALGO_RSNA_PSK,
    DOT11_AUTH_ALGO_WPA_PSK, DOT11_AUTH_ALGO_WPA3_SAE, DOT11_CIPHER_ALGO_NONE,
    DOT11_CIPHER_ALGO_TKIP, WLAN_AVAILABLE_NETWORK, WLAN_AVAILABLE_NETWORK_CONNECTED,
    WLAN_AVAILABLE_NETWORK_HAS_PROFILE, WLAN_AVAILABLE_NETWORK_LIST, WLAN_CONNECTION_MODE,
    WLAN_CONNECTION_PARAMETERS, WLAN_INTERFACE_INFO_LIST, WLAN_NOTIFICATION_SOURCE_ACM,
    WLAN_PROFILE_USER, WlanCloseHandle, WlanConnect, WlanDisconnect, WlanEnumInterfaces,
    WlanFreeMemory, WlanGetAvailableNetworkList, WlanOpenHandle, WlanRegisterNotification,
    WlanSaveTemporaryProfile, WlanScan, dot11_BSS_type_infrastructure,
    wlan_connection_mode_profile, wlan_connection_mode_temporary_profile,
};
use windows::core::{GUID, HSTRING, PCWSTR};

use crate::wifi_events::{self, JoinProblem, WifiEvents};
use crate::wifi_profile::{Password, Security, profile};

const CLIENT_VERSION: u32 = 2;
const DONE: u32 = 0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WifiNetwork {
    pub(crate) name: String,
    pub(crate) ssid: Vec<u8>,
    pub(crate) signal: u8,
    pub(crate) secured: bool,
    pub(crate) security: Security,
    pub(crate) connected: bool,
    /// The name under which Windows remembers it.
    pub(crate) saved_as: Option<String>,
}

impl WifiNetwork {
    pub(crate) fn id(&self) -> NetworkId {
        NetworkId {
            name: self.name.clone(),
            secured: self.secured,
        }
    }
}

/// An attempt to join a network that Windows accepted and has not finished.
pub(crate) struct Joining {
    adapter: GUID,
    ssid: Vec<u8>,
    /// The name to save it with once it works, if Windows did not remember it.
    save_as: Option<String>,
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

pub(crate) struct WifiClient {
    handle: HANDLE,
    events: Arc<WifiEvents>,
}

impl WifiClient {
    pub(crate) fn open() -> Option<Self> {
        let mut version = 0;
        let mut client = HANDLE::default();
        // SAFETY: both out pointers belong to this frame.
        let opened =
            unsafe { WlanOpenHandle(CLIENT_VERSION, None, &raw mut version, &raw mut client) };
        if opened != DONE {
            return None;
        }
        let events = Arc::new(WifiEvents::default());
        // SAFETY: the client is open and the events live until its handle is closed, which waits
        // for the calls under way.
        let _followed = unsafe {
            WlanRegisterNotification(
                client,
                WLAN_NOTIFICATION_SOURCE_ACM,
                true,
                Some(wifi_events::note),
                Some(Arc::as_ptr(&events).cast()),
                None,
                None,
            )
        };
        Some(Self {
            handle: client,
            events,
        })
    }

    pub(crate) fn join(
        &self,
        wanted: &NetworkId,
        password: Option<&Password>,
    ) -> Result<Joining, JoinProblem> {
        let (adapter, network) = self.find(wanted).ok_or(JoinProblem::OutOfRange)?;
        self.events.forget();
        let saved = network.saved_as.filter(|_| password.is_none());
        let accepted = if let Some(saved) = &saved {
            self.connect(&adapter, wlan_connection_mode_profile, saved)
        } else {
            let profile = profile(&network.name, &network.ssid, network.security, password)
                .ok_or(JoinProblem::NoAnswer)?;
            self.connect(&adapter, wlan_connection_mode_temporary_profile, &profile)
        };
        if !accepted {
            return Err(JoinProblem::NoAnswer);
        }
        Ok(Joining {
            adapter,
            ssid: network.ssid,
            save_as: saved.is_none().then_some(network.name),
        })
    }

    /// A network is only remembered once it works, so a wrong password is never saved.
    pub(crate) fn outcome(&self, joining: &Joining) -> Option<Result<(), JoinProblem>> {
        let outcome = self.events.outcome(joining.adapter, &joining.ssid)?;
        if let (Ok(()), Some(name)) = (&outcome, &joining.save_as)
            && !self.save(&joining.adapter, name, 0)
        {
            self.save(&joining.adapter, name, WLAN_PROFILE_USER);
        }
        Some(outcome)
    }

    pub(crate) fn leave(&self, network: &NetworkId) {
        if let Some((
            adapter,
            WifiNetwork {
                connected: true, ..
            },
        )) = self.find(network)
        {
            // SAFETY: the client is open and `adapter` outlives the call.
            let _left = unsafe { WlanDisconnect(self.handle, &raw const adapter, None) };
        }
    }

    fn find(&self, wanted: &NetworkId) -> Option<(GUID, WifiNetwork)> {
        best(self.adapters().into_iter().filter_map(|adapter| {
            let networks = strongest_of_each(self.networks_of(&adapter).ok()?);
            let network = networks
                .into_iter()
                .find(|network| network.id() == *wanted)?;
            Some((adapter, network))
        }))
    }

    fn connect(&self, adapter: &GUID, mode: WLAN_CONNECTION_MODE, profile: &str) -> bool {
        let profile = HSTRING::from(profile);
        let how = WLAN_CONNECTION_PARAMETERS {
            wlanConnectionMode: mode,
            strProfile: PCWSTR(profile.as_ptr()),
            dot11BssType: dot11_BSS_type_infrastructure,
            ..WLAN_CONNECTION_PARAMETERS::default()
        };
        // SAFETY: the client is open, and `adapter`, `how` and its text outlive the call.
        let asked = unsafe { WlanConnect(self.handle, adapter, &raw const how, None) };
        asked == DONE
    }

    fn save(&self, adapter: &GUID, name: &str, flags: u32) -> bool {
        // SAFETY: the client is open and both parameters outlive the call.
        let saved = unsafe {
            WlanSaveTemporaryProfile(
                self.handle,
                adapter,
                &HSTRING::from(name),
                PCWSTR::null(),
                flags,
                true,
                None,
            )
        };
        saved == DONE
    }

    pub(crate) fn scan(&self) {
        for adapter in self.adapters() {
            // SAFETY: the client is open and `adapter` outlives the call; the scan goes on alone.
            let _started = unsafe { WlanScan(self.handle, &raw const adapter, None, None, None) };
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
        let read = unsafe { WlanEnumInterfaces(self.handle, None, &raw mut list) };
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
        let read =
            unsafe { WlanGetAvailableNetworkList(self.handle, adapter, 0, None, &raw mut list) };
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
        unsafe { WlanCloseHandle(self.handle, None) };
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

/// The adapter that is connected to it, or one that needs no password, or the one that hears it best.
fn best<A>(found: impl Iterator<Item = (A, WifiNetwork)>) -> Option<(A, WifiNetwork)> {
    found.max_by_key(|(_, network)| {
        (
            network.connected,
            network.saved_as.is_some(),
            network.signal,
        )
    })
}

fn described(network: &WLAN_AVAILABLE_NETWORK) -> Option<WifiNetwork> {
    let length = usize::try_from(network.dot11Ssid.uSSIDLength).ok()?;
    let ssid = network.dot11Ssid.ucSSID.get(..length)?.to_vec();
    let name = String::from_utf8_lossy(&ssid).into_owned();
    let is_saved = network.dwFlags & WLAN_AVAILABLE_NETWORK_HAS_PROFILE != 0;
    (!name.trim().is_empty()).then(|| WifiNetwork {
        name,
        ssid,
        signal: u8::try_from(network.wlanSignalQuality.min(100)).unwrap_or_default(),
        secured: network.bSecurityEnabled.as_bool(),
        security: security_of(network),
        connected: network.dwFlags & WLAN_AVAILABLE_NETWORK_CONNECTED != 0,
        saved_as: is_saved.then(|| text_in(&network.strProfileName)),
    })
}

fn security_of(network: &WLAN_AVAILABLE_NETWORK) -> Security {
    let tkip = network.dot11DefaultCipherAlgorithm == DOT11_CIPHER_ALGO_TKIP;
    match network.dot11DefaultAuthAlgorithm {
        DOT11_AUTH_ALGO_80211_OPEN
            if network.dot11DefaultCipherAlgorithm == DOT11_CIPHER_ALGO_NONE =>
        {
            Security::Open
        }
        DOT11_AUTH_ALGO_OWE => Security::EnhancedOpen,
        DOT11_AUTH_ALGO_WPA_PSK => Security::Wpa { tkip },
        DOT11_AUTH_ALGO_RSNA_PSK => Security::Wpa2 { tkip },
        DOT11_AUTH_ALGO_WPA3_SAE => Security::Wpa3,
        _ => Security::Other,
    }
}

fn text_in(units: &[u16]) -> String {
    let end = units.iter().position(|unit| *unit == 0);
    String::from_utf16_lossy(&units[..end.unwrap_or(units.len())])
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
        match kept
            .iter_mut()
            .find(|known| (&known.name, known.secured) == (&network.name, network.secured))
        {
            Some(known) => known.saved_as = known.saved_as.take().or(network.saved_as),
            None => kept.push(network),
        }
    }
    kept
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::radios;
    use refined_windows_core::connections::RadioKind;

    pub(crate) fn joining() -> Joining {
        Joining {
            adapter: GUID::default(),
            ssid: Vec::new(),
            save_as: None,
        }
    }

    #[test]
    fn the_adapter_of_a_network_is_the_one_that_has_it() {
        let adapters = |networks: [WifiNetwork; 2]| best((1..).zip(networks)).map(|(a, _)| a);
        let (weak, strong) = (network("Home", 30), network("Home", 80));
        assert_eq!(adapters([strong.clone(), weak.clone()]), Some(1));
        let saved = WifiNetwork {
            saved_as: Some("Home".to_owned()),
            ..weak.clone()
        };
        assert_eq!(adapters([strong.clone(), saved.clone()]), Some(2));
        let connected = WifiNetwork {
            connected: true,
            ..weak
        };
        assert_eq!(adapters([connected, saved]), Some(1));
    }

    pub(crate) fn network(name: &str, signal: u8) -> WifiNetwork {
        WifiNetwork {
            name: name.to_owned(),
            ssid: name.as_bytes().to_vec(),
            signal,
            secured: true,
            security: Security::Wpa2 { tkip: false },
            connected: false,
            saved_as: None,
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
            security: Security::Open,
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
        named.dot11DefaultAuthAlgorithm = DOT11_AUTH_ALGO_80211_OPEN;
        let open = WifiNetwork {
            secured: false,
            security: Security::Open,
            ..network("Home", 80)
        };
        assert_eq!(described(&named), Some(open.clone()));
        named.dwFlags = WLAN_AVAILABLE_NETWORK_HAS_PROFILE;
        named.strProfileName[..2].copy_from_slice(&[u16::from(b'H'), u16::from(b'2')]);
        let saved_as = Some("H2".to_owned());
        assert_eq!(described(&named), Some(WifiNetwork { saved_as, ..open }));
    }

    #[test]
    fn a_saved_network_is_remembered_even_if_another_point_of_it_is_stronger() {
        let saved = WifiNetwork {
            saved_as: Some("Home".to_owned()),
            ..network("Home", 40)
        };
        let found = strongest_of_each(vec![saved, network("Home", 90)]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].signal, 90);
        assert_eq!(found[0].saved_as.as_deref(), Some("Home"));
    }

    #[test]
    #[ignore = "turns to the real adapter with a network that does not exist"]
    fn windows_takes_our_profiles_and_says_when_a_network_is_missing() {
        let was_off = radios::is_on(RadioKind::Wifi) == Some(false);
        if was_off {
            radios::turn(RadioKind::Wifi, true).unwrap();
            std::thread::sleep(std::time::Duration::from_secs(3));
        }
        let outcomes = missing_network_with_each_security();
        if was_off {
            radios::turn(RadioKind::Wifi, false).unwrap();
        }
        assert_eq!(outcomes, [Some(Err(JoinProblem::OutOfRange)); 5]);
    }

    fn missing_network_with_each_security() -> Vec<Option<Result<(), JoinProblem>>> {
        let client = WifiClient::open().unwrap();
        let adapter = client.adapters()[0];
        let password = Password::new("not a real one").unwrap();
        let name = "refined-windows-missing";
        let outcome_with = |security: Security| {
            let password = security.needs_password().then_some(&password);
            let text = profile(name, name.as_bytes(), security, password).unwrap();
            client.events.forget();
            let accepted = client.connect(&adapter, wlan_connection_mode_temporary_profile, &text);
            println!("{security:?}: accepted {accepted}");
            (0..300).find_map(|_| {
                std::thread::sleep(std::time::Duration::from_millis(50));
                client.events.outcome(adapter, name.as_bytes())
            })
        };
        [
            Security::Open,
            Security::EnhancedOpen,
            Security::Wpa { tkip: true },
            Security::Wpa2 { tkip: false },
            Security::Wpa3,
        ]
        .into_iter()
        .map(outcome_with)
        .collect()
    }
}
