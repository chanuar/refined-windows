use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender};
use windows::Win32::NetworkManagement::IpHelper::{
    GetBestInterface, GetIfEntry2, GetNetworkConnectivityHint, IF_TYPE_IEEE80211, MIB_IF_ROW2,
};
use windows::Win32::Networking::WinSock::{
    NL_NETWORK_CONNECTIVITY_HINT, NetworkConnectivityLevelHintConstrainedInternetAccess,
    NetworkConnectivityLevelHintInternetAccess,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};

const PUBLIC_ADDRESS: u32 = u32::from_ne_bytes([1, 1, 1, 1]);
const NO_ERROR: u32 = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Network {
    Offline,
    Wired,
    Wireless,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Volume {
    pub(crate) percent: u8,
    pub(crate) muted: bool,
}

#[derive(Default)]
pub(crate) struct StatusArea {
    devices: Option<IMMDeviceEnumerator>,
}

impl StatusArea {
    pub(crate) fn network() -> Network {
        let mut hint = NL_NETWORK_CONNECTIVITY_HINT::default();
        // SAFETY: `hint` is a valid out pointer owned by this frame.
        let read = unsafe { GetNetworkConnectivityHint(&raw mut hint) };
        let online = read.is_ok()
            && (hint.ConnectivityLevel == NetworkConnectivityLevelHintInternetAccess
                || hint.ConnectivityLevel == NetworkConnectivityLevelHintConstrainedInternetAccess);
        if !online {
            return Network::Offline;
        }
        if route_is_wireless() {
            Network::Wireless
        } else {
            Network::Wired
        }
    }

    pub(crate) fn volume(&mut self) -> Option<Volume> {
        let devices = self.devices()?;
        // SAFETY: `devices` is a live enumerator created on this thread.
        let device = unsafe { devices.GetDefaultAudioEndpoint(eRender, eConsole) }.ok()?;
        // SAFETY: `device` is live; no activation parameters are needed for this interface.
        let endpoint: IAudioEndpointVolume = unsafe { device.Activate(CLSCTX_ALL, None) }.ok()?;
        // SAFETY: `endpoint` is a live endpoint volume interface.
        let level = unsafe { endpoint.GetMasterVolumeLevelScalar() }.ok()?;
        // SAFETY: as above.
        let muted = unsafe { endpoint.GetMute() }.ok()?.as_bool();
        Some(Volume {
            percent: percent_of(level),
            muted,
        })
    }

    fn devices(&mut self) -> Option<&IMMDeviceEnumerator> {
        if self.devices.is_none() {
            // SAFETY: COM is initialised on the UI thread by the composition dispatcher queue.
            self.devices = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.ok();
        }
        self.devices.as_ref()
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

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the level is clamped to 0..=1 before scaling to a percent"
)]
fn percent_of(level: f32) -> u8 {
    (level.clamp(0.0, 1.0) * 100.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_round_to_whole_percents() {
        assert_eq!(percent_of(0.0), 0);
        assert_eq!(percent_of(0.555), 56);
        assert_eq!(percent_of(1.2), 100);
        assert_eq!(percent_of(-0.1), 0);
    }
}
