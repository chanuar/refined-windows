use std::ffi::c_void;
use std::process::{Command, ExitCode, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Media::Audio::{
    ERole, IMMDeviceEnumerator, MMDeviceEnumerator, eCommunications, eConsole, eMultimedia, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::core::{GUID, HRESULT, HSTRING, IUnknown, PCWSTR, Result, interface};

use crate::open_windows::take_co_task_string;

pub(crate) const COMMAND: &str = "use-output";
const POLICY_CONFIG: GUID = GUID::from_u128(0x870a_f99c_171d_4f9e_af0d_e63d_f40c_2bc9);
const LONGEST_WAIT: Duration = Duration::from_secs(3);
const LOOK_EVERY: Duration = Duration::from_millis(15);

/// Windows has no documented way to choose the output. This interface is internal and may change
/// in any update, so it is only called from a process of its own that ends at once.
#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    fn get_mix_format(&self, device: PCWSTR, format: *mut *mut c_void) -> HRESULT;
    fn get_device_format(&self, device: PCWSTR, default: i32, format: *mut *mut c_void) -> HRESULT;
    fn reset_device_format(&self, device: PCWSTR) -> HRESULT;
    fn set_device_format(
        &self,
        device: PCWSTR,
        endpoint: *const c_void,
        mix: *const c_void,
    ) -> HRESULT;
    fn get_processing_period(
        &self,
        device: PCWSTR,
        default: i32,
        usual: *mut i64,
        shortest: *mut i64,
    ) -> HRESULT;
    fn set_processing_period(&self, device: PCWSTR, period: *const i64) -> HRESULT;
    fn get_share_mode(&self, device: PCWSTR, mode: *mut c_void) -> HRESULT;
    fn set_share_mode(&self, device: PCWSTR, mode: *const c_void) -> HRESULT;
    fn get_property_value(&self, device: PCWSTR, key: *const c_void, value: *mut c_void)
    -> HRESULT;
    fn set_property_value(
        &self,
        device: PCWSTR,
        key: *const c_void,
        value: *const c_void,
    ) -> HRESULT;
    fn set_default_endpoint(&self, device: PCWSTR, role: ERole) -> HRESULT;
}

pub(crate) fn run(device: &str) -> ExitCode {
    if choose(device).is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn choose(device: &str) -> Result<()> {
    // SAFETY: this process ends right after, so COM is never uninitialized by hand.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok()?;
    // SAFETY: COM is initialized on this thread and a class without the interface only fails.
    let policy: IPolicyConfig = unsafe { CoCreateInstance(&POLICY_CONFIG, None, CLSCTX_ALL) }?;
    let used = Defaults::read()?;
    let mut moved = Vec::new();
    for role in used.roles_to_move() {
        if let Err(error) = set_default(&policy, device, role) {
            for role in moved {
                if let Some(before) = used.of(role) {
                    let _restored = set_default(&policy, before, role);
                }
            }
            return Err(error);
        }
        moved.push(role);
    }
    Ok(())
}

fn set_default(policy: &IPolicyConfig, device: &str, role: ERole) -> Result<()> {
    let device = HSTRING::from(device);
    // SAFETY: `policy` is live and `device` is null terminated and outlives the call.
    unsafe { policy.set_default_endpoint(PCWSTR(device.as_ptr()), role) }.ok()
}

struct Defaults {
    general: Option<String>,
    multimedia: Option<String>,
    calls: Option<String>,
}

impl Defaults {
    fn read() -> Result<Self> {
        // SAFETY: COM is initialized on this thread by the caller.
        let devices: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }?;
        let used_for = |role| {
            // SAFETY: the enumerator is live.
            let device = unsafe { devices.GetDefaultAudioEndpoint(eRender, role) }.ok()?;
            // SAFETY: the device is live and `take_co_task_string` owns the string.
            take_co_task_string(unsafe { device.GetId() }.ok()?)
        };
        Ok(Self {
            general: used_for(eConsole),
            multimedia: used_for(eMultimedia),
            calls: used_for(eCommunications),
        })
    }

    fn of(&self, role: ERole) -> Option<&str> {
        let device = if role == eCommunications {
            &self.calls
        } else if role == eMultimedia {
            &self.multimedia
        } else {
            &self.general
        };
        device.as_deref()
    }

    /// Calls keep their own device when the user chose one apart from the rest of the sound.
    fn roles_to_move(&self) -> Vec<ERole> {
        let calls_are_apart = self.calls.is_some() && self.calls != self.multimedia;
        let mut roles = vec![eConsole, eMultimedia];
        if !calls_are_apart {
            roles.push(eCommunications);
        }
        roles
    }
}

pub(crate) fn choose_in_own_process(device: &str) -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let Ok(mut child) = Command::new(exe)
        .args([COMMAND, device])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let deadline = Instant::now() + LONGEST_WAIT;
    while Instant::now() < deadline {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) => thread::sleep(LOOK_EVERY),
            Err(_) => break,
        }
    }
    let _killed = child.kill();
    let _ended = child.wait();
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn defaults(sound: &str, calls: Option<&str>) -> Defaults {
        Defaults {
            general: Some(sound.to_owned()),
            multimedia: Some(sound.to_owned()),
            calls: calls.map(str::to_owned),
        }
    }

    #[test]
    fn calls_follow_the_sound_unless_they_have_their_own_device() {
        let all = [eConsole, eMultimedia, eCommunications];
        assert_eq!(defaults("speakers", Some("speakers")).roles_to_move(), all);
        assert_eq!(defaults("speakers", None).roles_to_move(), all);
        assert_eq!(
            defaults("speakers", Some("headset")).roles_to_move(),
            [eConsole, eMultimedia]
        );
    }
}
