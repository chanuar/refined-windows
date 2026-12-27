use std::ptr;

use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_ContainerId;
use windows::Win32::Media::Audio::{
    DEVICE_STATE_ACTIVE, DEVICE_STATE_DISABLED, DEVICE_STATEMASK_ALL, IDeviceTopology, IMMDevice,
    IMMDeviceEnumerator, MMDeviceEnumerator, eAll,
};
use windows::Win32::Media::KernelStreaming::{
    IKsControl, KSIDENTIFIER, KSIDENTIFIER_0, KSIDENTIFIER_0_0, KSPROPERTY_ONESHOT_DISCONNECT,
    KSPROPERTY_ONESHOT_RECONNECT, KSPROPERTY_TYPE_GET, KSPROPSETID_BtAudio,
};
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToGUID};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, STGM_READ};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::core::{GUID, HSTRING, Result};

use crate::open_windows::take_co_task_string;

/// The sound services of the paired headphones and speakers. Windows connects and disconnects
/// only this kind of Bluetooth device on request.
pub(crate) struct BluetoothAudio {
    devices: IMMDeviceEnumerator,
    services: Vec<Service>,
}

struct Service {
    driver: String,
    container: GUID,
    in_use: bool,
}

impl BluetoothAudio {
    pub(crate) fn find() -> Result<Self> {
        // SAFETY: COM is initialized on this thread by the caller.
        let devices: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }?;
        // SAFETY: the enumerator is live.
        let found = unsafe {
            devices.EnumAudioEndpoints(
                eAll,
                windows::Win32::Media::Audio::DEVICE_STATE(
                    DEVICE_STATEMASK_ALL & !DEVICE_STATE_DISABLED.0,
                ),
            )
        }?;
        // SAFETY: the collection is live.
        let count = unsafe { found.GetCount() }?;
        let services = (0..count)
            // SAFETY: `index` is below the count; a stale one only fails.
            .filter_map(|index| Service::of(&unsafe { found.Item(index) }.ok()?).ok()?)
            .collect();
        Ok(Self { devices, services })
    }

    /// Whether Windows can play through the device now, or `None` when it has no sound service.
    /// A device may keep its radio link without giving any sound.
    pub(crate) fn is_playable(&self, address: u64) -> Option<bool> {
        let container = self.container_of(address)?;
        Some(
            self.services
                .iter()
                .any(|service| service.container == container && service.in_use),
        )
    }

    /// Windows only takes note: the device connects some seconds later, or never.
    pub(crate) fn ask(&self, address: u64, connect: bool) -> bool {
        let Some(container) = self.container_of(address) else {
            return false;
        };
        self.services
            .iter()
            .filter(|service| service.container == container)
            .map(|service| self.ask_service(&service.driver, connect).is_ok())
            .fold(false, |any, accepted| any | accepted)
    }

    fn container_of(&self, address: u64) -> Option<GUID> {
        self.services
            .iter()
            .find(|service| names_device(&service.driver, address))
            .map(|service| service.container)
    }

    fn ask_service(&self, driver: &str, connect: bool) -> Result<()> {
        // SAFETY: the enumerator is live and the string outlives the call.
        let device = unsafe { self.devices.GetDevice(&HSTRING::from(driver)) }?;
        // SAFETY: the device is live and this interface takes no activation parameters.
        let control: IKsControl = unsafe { device.Activate(CLSCTX_ALL, None) }?;
        let order = if connect {
            KSPROPERTY_ONESHOT_RECONNECT
        } else {
            KSPROPERTY_ONESHOT_DISCONNECT
        };
        let property = KSIDENTIFIER {
            Anonymous: KSIDENTIFIER_0 {
                Anonymous: KSIDENTIFIER_0_0 {
                    Set: KSPROPSETID_BtAudio,
                    Id: order.0.cast_unsigned(),
                    Flags: KSPROPERTY_TYPE_GET,
                },
            },
        };
        let length = u32::try_from(size_of::<KSIDENTIFIER>()).unwrap_or_default();
        let mut returned = 0;
        // SAFETY: `property` and `returned` outlive the call, and this property has no data.
        unsafe {
            control.KsProperty(
                &raw const property,
                length,
                ptr::null_mut(),
                0,
                &raw mut returned,
            )
        }
    }
}

impl Service {
    fn of(device: &IMMDevice) -> Result<Option<Self>> {
        // SAFETY: the device is live and this interface takes no activation parameters.
        let topology: IDeviceTopology = unsafe { device.Activate(CLSCTX_ALL, None) }?;
        // SAFETY: the topology is live and every endpoint has one connector.
        let connector = unsafe { topology.GetConnector(0) }?;
        // SAFETY: the connector is live and `take_co_task_string` owns the string.
        let driver = take_co_task_string(unsafe { connector.GetDeviceIdConnectedTo() }?);
        let Some(driver) = driver.filter(|driver| is_bluetooth(driver)) else {
            return Ok(None);
        };
        Ok(Some(Self {
            container: container_of(device)?,
            driver,
            // SAFETY: the device is live.
            in_use: unsafe { device.GetState() }? == DEVICE_STATE_ACTIVE,
        }))
    }
}

fn container_of(device: &IMMDevice) -> Result<GUID> {
    // SAFETY: the device is live and is only read.
    let store: IPropertyStore = unsafe { device.OpenPropertyStore(STGM_READ) }?;
    // SAFETY: the key is a constant that outlives the call.
    let mut value = unsafe { store.GetValue(&PKEY_Device_ContainerId) }?;
    // SAFETY: `value` was filled in by the property store.
    let container = unsafe { PropVariantToGUID(&raw const value) };
    // SAFETY: `value` is owned by this frame and is not used afterwards.
    let _cleared = unsafe { PropVariantClear(&raw mut value) };
    container
}

fn is_bluetooth(driver: &str) -> bool {
    let driver = driver.to_ascii_lowercase();
    driver.contains("bthenum#") || driver.contains("bthhfenum#")
}

/// The music service carries the address of the device; the one for calls does not, but both
/// belong to the same container.
fn names_device(driver: &str, address: u64) -> bool {
    driver
        .to_ascii_lowercase()
        .contains(&format!("&{address:012x}_"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MUSIC: &str = r"{2}.\\?\bthenum#{0000110b-0000-1000-8000-00805f9b34fb}_vid&0001&pid&0002#7&1&0&0A1B2C3D4E5F_c00000000#{6994ad04-93ef-11d0-a3cc-00a0c9223196}\src";
    const CALLS: &str =
        r"{2}.\\?\bthhfenum#bthhfpaudio#8&1&1&97#{6994ad04-93ef-11d0-a3cc-00a0c9223196}\wave";
    const CABLE: &str =
        r"{2}.\\?\usb#vid_0001&pid_0002#6&1&0&0000#{6994ad04-93ef-11d0-a3cc-00a0c9223196}\wave";

    #[test]
    fn only_bluetooth_services_are_kept() {
        assert!(is_bluetooth(MUSIC));
        assert!(is_bluetooth(CALLS));
        assert!(!is_bluetooth(CABLE));
    }

    #[test]
    fn the_address_in_the_service_finds_the_device() {
        assert!(names_device(MUSIC, 0x0A1B_2C3D_4E5F));
        assert!(!names_device(MUSIC, 0x0A1B_2C3D_4E5E));
        assert!(!names_device(CALLS, 0x0A1B_2C3D_4E5F));
    }
}
