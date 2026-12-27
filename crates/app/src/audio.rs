#![expect(
    clippy::inline_always,
    reason = "the windows implement macro marks its generated conversions inline(always)"
)]

use std::sync::Arc;

use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{ERROR_NOT_FOUND, PROPERTYKEY, S_OK};
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::{
    AUDIO_VOLUME_NOTIFICATION_DATA, AudioSessionStateActive, AudioSessionStateExpired,
    DEVICE_STATE, DEVICE_STATE_ACTIVE, DigitalAudioDisplayDevice, EDataFlow, ERole,
    EndpointFormFactor, Handset, Headphones, Headset, IAudioSessionControl2, IAudioSessionManager2,
    IMMDevice, IMMDeviceEnumerator, IMMNotificationClient, IMMNotificationClient_Impl,
    ISimpleAudioVolume, MMDeviceEnumerator, PKEY_AudioEndpoint_FormFactor, eConsole, eRender,
};
use windows::Win32::System::Com::StructuredStorage::{
    PropVariantClear, PropVariantToStringAlloc, PropVariantToUInt32,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, STGM_READ};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::core::{Interface, PCWSTR, Result, implement};

use crate::open_windows::take_co_task_string;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Volume {
    pub(crate) percent: u8,
    pub(crate) muted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OutputKind {
    Speakers,
    Headphones,
    Headset,
    Screen,
}

pub(crate) type OnSoundChange = Arc<dyn Fn(Change) + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Change {
    Volume,
    Devices,
}

pub(crate) struct AudioDevices {
    devices: IMMDeviceEnumerator,
    watcher: IMMNotificationClient,
}

impl AudioDevices {
    pub(crate) fn new(on_change: OnSoundChange) -> Result<Self> {
        // SAFETY: COM is initialized on this thread by the caller.
        let devices: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }?;
        let watcher: IMMNotificationClient = DeviceWatcher(on_change).into();
        // SAFETY: `watcher` stays alive in this value until it is unregistered on drop.
        unsafe { devices.RegisterEndpointNotificationCallback(&watcher) }?;
        Ok(Self { devices, watcher })
    }

    /// `None` when the PC has no output; an error when the sound service does not answer.
    pub(crate) fn default_output(&self) -> Result<Option<Device>> {
        // SAFETY: the enumerator is live.
        match unsafe { self.devices.GetDefaultAudioEndpoint(eRender, eConsole) } {
            Ok(device) => Ok(Device::new(device)),
            Err(error) if error.code() == ERROR_NOT_FOUND.to_hresult() => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn outputs(&self) -> Vec<Device> {
        // SAFETY: the enumerator is live.
        let Ok(found) = (unsafe {
            self.devices
                .EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)
        }) else {
            return Vec::new();
        };
        // SAFETY: the collection is live.
        let count = unsafe { found.GetCount() }.unwrap_or_default();
        (0..count)
            // SAFETY: `index` is below the count; a stale one only fails.
            .filter_map(|index| Device::new(unsafe { found.Item(index) }.ok()?))
            .collect()
    }
}

impl Drop for AudioDevices {
    fn drop(&mut self) {
        // SAFETY: the watcher was registered with this enumerator when the value was made.
        let _unregistered = unsafe {
            self.devices
                .UnregisterEndpointNotificationCallback(&self.watcher)
        };
    }
}

pub(crate) struct Device {
    device: IMMDevice,
    pub(crate) id: String,
}

impl Device {
    fn new(device: IMMDevice) -> Option<Self> {
        // SAFETY: the device is live and the caller of `take_co_task_string` owns the string.
        let id = unsafe { device.GetId() }.ok()?;
        let id = take_co_task_string(id)?;
        Some(Self { device, id })
    }

    pub(crate) fn name(&self) -> Option<String> {
        let mut value = self.property(&PKEY_Device_FriendlyName)?;
        // SAFETY: `value` was filled in by the property store.
        let text = unsafe { PropVariantToStringAlloc(&raw const value) }
            .ok()
            .and_then(take_co_task_string);
        // SAFETY: `value` is owned by this frame and is not used afterwards.
        let _cleared = unsafe { PropVariantClear(&raw mut value) };
        text.filter(|text| !text.is_empty())
    }

    pub(crate) fn kind(&self) -> OutputKind {
        let factor = self
            .property(&PKEY_AudioEndpoint_FormFactor)
            // SAFETY: `value` is a number or empty, so there is nothing in it to free.
            .and_then(|value| unsafe { PropVariantToUInt32(&raw const value) }.ok());
        kind_of(factor)
    }

    fn property(
        &self,
        key: &PROPERTYKEY,
    ) -> Option<windows::Win32::System::Com::StructuredStorage::PROPVARIANT> {
        // SAFETY: the device is live and is only read.
        let store: IPropertyStore = unsafe { self.device.OpenPropertyStore(STGM_READ) }.ok()?;
        // SAFETY: `key` is a valid property key that outlives the call.
        unsafe { store.GetValue(key) }.ok()
    }

    pub(crate) fn main_volume(&self, on_change: OnSoundChange) -> Result<MainVolume> {
        // SAFETY: the device is live and this interface takes no activation parameters.
        let endpoint: IAudioEndpointVolume = unsafe { self.device.Activate(CLSCTX_ALL, None) }?;
        let watcher: IAudioEndpointVolumeCallback = VolumeWatcher(on_change).into();
        // SAFETY: `watcher` stays alive in the returned value until it is unregistered on drop.
        unsafe { endpoint.RegisterControlChangeNotify(&watcher) }?;
        Ok(MainVolume { endpoint, watcher })
    }

    pub(crate) fn sessions(&self) -> Vec<Session> {
        self.read_sessions().unwrap_or_default()
    }

    fn read_sessions(&self) -> Result<Vec<Session>> {
        // SAFETY: the device is live and this interface takes no activation parameters.
        let manager: IAudioSessionManager2 = unsafe { self.device.Activate(CLSCTX_ALL, None) }?;
        // SAFETY: the manager is live.
        let list = unsafe { manager.GetSessionEnumerator() }?;
        // SAFETY: the list is live.
        let count = unsafe { list.GetCount() }?;
        Ok((0..count)
            // SAFETY: `index` is below the count.
            .filter_map(|index| Session::new(&unsafe { list.GetSession(index) }.ok()?.cast().ok()?))
            .collect())
    }
}

pub(crate) struct Session {
    volume: ISimpleAudioVolume,
    pub(crate) process: u32,
    pub(crate) is_playing: bool,
}

impl Session {
    fn new(control: &IAudioSessionControl2) -> Option<Self> {
        // SAFETY: the session is live.
        let state = unsafe { control.GetState() }.ok()?;
        // SAFETY: as above.
        let belongs_to_windows = unsafe { control.IsSystemSoundsSession() } == S_OK;
        if belongs_to_windows || state == AudioSessionStateExpired {
            return None;
        }
        // SAFETY: as above; a session shared by several processes gives the first one.
        let process = unsafe { control.GetProcessId() }.ok()?;
        Some(Self {
            volume: control.cast().ok()?,
            process,
            is_playing: state == AudioSessionStateActive,
        })
    }

    pub(crate) fn volume(&self) -> Option<Volume> {
        // SAFETY: the session volume is live.
        let level = unsafe { self.volume.GetMasterVolume() }.ok()?;
        // SAFETY: as above.
        let muted = unsafe { self.volume.GetMute() }.ok()?.as_bool();
        Some(Volume {
            percent: percent_of(level),
            muted,
        })
    }

    pub(crate) fn set_percent(&self, percent: u8) {
        // SAFETY: the session volume is live and no event context is given.
        let set = unsafe {
            self.volume
                .SetMasterVolume(level_of(percent), std::ptr::null())
        };
        if set.is_ok() && percent > 0 {
            // SAFETY: as above.
            let _unmuted = unsafe { self.volume.SetMute(false, std::ptr::null()) };
        }
    }
}

pub(crate) struct MainVolume {
    endpoint: IAudioEndpointVolume,
    watcher: IAudioEndpointVolumeCallback,
}

impl MainVolume {
    pub(crate) fn read(&self) -> Option<Volume> {
        // SAFETY: the endpoint is live.
        let level = unsafe { self.endpoint.GetMasterVolumeLevelScalar() }.ok()?;
        // SAFETY: as above.
        let muted = unsafe { self.endpoint.GetMute() }.ok()?.as_bool();
        Some(Volume {
            percent: percent_of(level),
            muted,
        })
    }

    pub(crate) fn set_percent(&self, percent: u8) {
        // SAFETY: the endpoint is live and no event context is given.
        let set = unsafe {
            self.endpoint
                .SetMasterVolumeLevelScalar(level_of(percent), std::ptr::null())
        };
        if set.is_ok() && percent > 0 {
            self.set_muted(false);
        }
    }

    pub(crate) fn set_muted(&self, muted: bool) {
        // SAFETY: the endpoint is live and no event context is given.
        let _set = unsafe { self.endpoint.SetMute(muted, std::ptr::null()) };
    }
}

impl Drop for MainVolume {
    fn drop(&mut self) {
        // SAFETY: the watcher was registered with this endpoint when the value was made.
        let _unregistered = unsafe { self.endpoint.UnregisterControlChangeNotify(&self.watcher) };
    }
}

#[implement(IMMNotificationClient)]
struct DeviceWatcher(OnSoundChange);

impl IMMNotificationClient_Impl for DeviceWatcher_Impl {
    fn OnDeviceStateChanged(&self, _device: &PCWSTR, _state: DEVICE_STATE) -> Result<()> {
        (self.0)(Change::Devices);
        Ok(())
    }

    fn OnDeviceAdded(&self, _device: &PCWSTR) -> Result<()> {
        (self.0)(Change::Devices);
        Ok(())
    }

    fn OnDeviceRemoved(&self, _device: &PCWSTR) -> Result<()> {
        (self.0)(Change::Devices);
        Ok(())
    }

    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _device: &PCWSTR) -> Result<()> {
        if flow == eRender && role == eConsole {
            (self.0)(Change::Devices);
        }
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _device: &PCWSTR, key: &PROPERTYKEY) -> Result<()> {
        if *key == PKEY_Device_FriendlyName {
            (self.0)(Change::Devices);
        }
        Ok(())
    }
}

#[implement(IAudioEndpointVolumeCallback)]
struct VolumeWatcher(OnSoundChange);

impl IAudioEndpointVolumeCallback_Impl for VolumeWatcher_Impl {
    fn OnNotify(&self, _change: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        (self.0)(Change::Volume);
        Ok(())
    }
}

fn kind_of(factor: Option<u32>) -> OutputKind {
    let is = |kind: EndpointFormFactor| {
        factor.is_some_and(|factor| i64::from(factor) == i64::from(kind.0))
    };
    if is(Headphones) {
        OutputKind::Headphones
    } else if is(Headset) || is(Handset) {
        OutputKind::Headset
    } else if is(DigitalAudioDisplayDevice) {
        OutputKind::Screen
    } else {
        OutputKind::Speakers
    }
}

fn level_of(percent: u8) -> f32 {
    f32::from(percent.min(100)) / 100.0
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

    #[test]
    fn every_percent_survives_the_trip_to_windows_and_back() {
        for percent in 0..=100 {
            assert_eq!(percent_of(level_of(percent)), percent);
        }
    }

    #[test]
    fn the_shape_of_the_device_chooses_its_icon() {
        assert_eq!(kind_of(Some(3)), OutputKind::Headphones);
        assert_eq!(kind_of(Some(5)), OutputKind::Headset);
        assert_eq!(kind_of(Some(9)), OutputKind::Screen);
        assert_eq!(kind_of(Some(1)), OutputKind::Speakers);
        assert_eq!(kind_of(None), OutputKind::Speakers);
    }
}
