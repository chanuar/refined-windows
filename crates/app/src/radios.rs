use refined_windows_core::connections::RadioKind;
use windows::Devices::Bluetooth::{BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice};
use windows::Devices::Enumeration::DeviceInformation;
use windows::Devices::Radios::{Radio, RadioAccessStatus, RadioKind as WindowsKind, RadioState};
use windows::Networking::Connectivity::{NetworkConnectivityLevel, NetworkInformation};
use windows::core::Result;

const AUDIO: u32 = 4;
const PHONE: u32 = 2;
const PERIPHERAL: u32 = 5;
const LOW_ENERGY_INPUT: u16 = 15;
const LOW_ENERGY_AUDIO: u16 = 37;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DeviceKind {
    Headphones,
    Headset,
    Speaker,
    Mouse,
    Keyboard,
    Gamepad,
    Phone,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PairedDevice {
    pub(crate) address: u64,
    pub(crate) name: String,
    pub(crate) kind: DeviceKind,
    pub(crate) connected: bool,
}

/// `None` when the PC has no such radio.
pub(crate) fn is_on(kind: RadioKind) -> Option<bool> {
    let radio = radio(kind).ok()??;
    Some(radio.State().ok()? == RadioState::On)
}

pub(crate) fn turn(kind: RadioKind, on: bool) -> Result<bool> {
    if Radio::RequestAccessAsync()?.join()? != RadioAccessStatus::Allowed {
        return Ok(false);
    }
    let Some(radio) = radio(kind)? else {
        return Ok(false);
    };
    let state = if on { RadioState::On } else { RadioState::Off };
    Ok(radio.SetStateAsync(state)?.join()? == RadioAccessStatus::Allowed)
}

fn radio(kind: RadioKind) -> Result<Option<Radio>> {
    let wanted = match kind {
        RadioKind::Wifi => WindowsKind::WiFi,
        RadioKind::Bluetooth => WindowsKind::Bluetooth,
    };
    Ok(Radio::GetRadiosAsync()?
        .join()?
        .into_iter()
        .find(|radio| radio.Kind() == Ok(wanted)))
}

pub(crate) fn connected_wifi() -> Option<String> {
    NetworkInformation::GetConnectionProfiles()
        .ok()?
        .into_iter()
        .find(|profile| {
            profile.IsWlanConnectionProfile() == Ok(true)
                && profile
                    .GetNetworkConnectivityLevel()
                    .is_ok_and(|level| level != NetworkConnectivityLevel::None)
        })
        .and_then(|profile| profile.ProfileName().ok())
        .map(|name| name.to_string_lossy())
}

pub(crate) fn paired_devices() -> Vec<PairedDevice> {
    let mut devices = classic_devices().unwrap_or_default();
    for device in low_energy_devices().unwrap_or_default() {
        match devices
            .iter_mut()
            .find(|known| known.address == device.address)
        {
            Some(known) => known.connected |= device.connected,
            None => devices.push(device),
        }
    }
    devices.sort_by(|first, second| {
        second
            .connected
            .cmp(&first.connected)
            .then_with(|| first.name.to_lowercase().cmp(&second.name.to_lowercase()))
    });
    devices
}

fn classic_devices() -> Result<Vec<PairedDevice>> {
    let paired = BluetoothDevice::GetDeviceSelectorFromPairingState(true)?;
    Ok(DeviceInformation::FindAllAsyncAqsFilter(&paired)?
        .join()?
        .into_iter()
        .filter_map(|found| classic_device(&found).ok())
        .collect())
}

fn classic_device(found: &DeviceInformation) -> Result<PairedDevice> {
    let device = BluetoothDevice::FromIdAsync(&found.Id()?)?.join()?;
    Ok(PairedDevice {
        address: device.BluetoothAddress()?,
        name: device.Name()?.to_string_lossy(),
        kind: kind_of_class(device.ClassOfDevice()?.RawValue()?),
        connected: device.ConnectionStatus()? == BluetoothConnectionStatus::Connected,
    })
}

fn low_energy_devices() -> Result<Vec<PairedDevice>> {
    let paired = BluetoothLEDevice::GetDeviceSelectorFromPairingState(true)?;
    Ok(DeviceInformation::FindAllAsyncAqsFilter(&paired)?
        .join()?
        .into_iter()
        .filter_map(|found| low_energy_device(&found).ok())
        .collect())
}

fn low_energy_device(found: &DeviceInformation) -> Result<PairedDevice> {
    let device = BluetoothLEDevice::FromIdAsync(&found.Id()?)?.join()?;
    let appearance = device.Appearance()?;
    Ok(PairedDevice {
        address: device.BluetoothAddress()?,
        name: device.Name()?.to_string_lossy(),
        kind: kind_of_appearance(appearance.Category()?, appearance.SubCategory()?),
        connected: device.ConnectionStatus()? == BluetoothConnectionStatus::Connected,
    })
}

const fn kind_of_class(class: u32) -> DeviceKind {
    let major = (class >> 8) & 0x1F;
    let minor = (class >> 2) & 0x3F;
    match (major, minor) {
        (AUDIO, 1 | 2) => DeviceKind::Headset,
        (AUDIO, 6) => DeviceKind::Headphones,
        (AUDIO, _) => DeviceKind::Speaker,
        (PHONE, _) => DeviceKind::Phone,
        (PERIPHERAL, 1 | 2) => DeviceKind::Gamepad,
        (PERIPHERAL, 16..=31) => DeviceKind::Keyboard,
        (PERIPHERAL, 32..=47) => DeviceKind::Mouse,
        _ => DeviceKind::Other,
    }
}

const fn kind_of_appearance(category: u16, sub_category: u16) -> DeviceKind {
    match (category, sub_category) {
        (LOW_ENERGY_INPUT, 1) => DeviceKind::Keyboard,
        (LOW_ENERGY_INPUT, 2) => DeviceKind::Mouse,
        (LOW_ENERGY_INPUT, 3 | 4) => DeviceKind::Gamepad,
        (LOW_ENERGY_AUDIO, 2) => DeviceKind::Headset,
        (LOW_ENERGY_AUDIO, _) => DeviceKind::Headphones,
        _ => DeviceKind::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_class_of_a_device_chooses_its_icon() {
        assert_eq!(kind_of_class(0x24_0404), DeviceKind::Headset);
        assert_eq!(kind_of_class(0x24_0418), DeviceKind::Headphones);
        assert_eq!(kind_of_class(0x24_0414), DeviceKind::Speaker);
        assert_eq!(kind_of_class(0x5A_020C), DeviceKind::Phone);
        assert_eq!(kind_of_class(0x00_2508), DeviceKind::Gamepad);
        assert_eq!(kind_of_class(0x00_2540), DeviceKind::Keyboard);
        assert_eq!(kind_of_class(0x00_2580), DeviceKind::Mouse);
        assert_eq!(kind_of_class(0), DeviceKind::Other);
        assert_eq!(kind_of_appearance(15, 2), DeviceKind::Mouse);
        assert_eq!(kind_of_appearance(37, 1), DeviceKind::Headphones);
        assert_eq!(kind_of_appearance(0, 0), DeviceKind::Other);
    }
}
