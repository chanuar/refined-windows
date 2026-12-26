use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::core::{PCWSTR, w};

use refined_windows_core::scene::ColorMode;

const ENERGY_SAVER_ON: u8 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Material {
    FollowSystem,
    AlwaysSolid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Look {
    Glass,
    Solid,
}

impl Material {
    pub(crate) fn current_look(self) -> Look {
        match self {
            Self::FollowSystem if transparency_enabled() && !energy_saver_on() => Look::Glass,
            Self::FollowSystem | Self::AlwaysSolid => Look::Solid,
        }
    }
}

pub(crate) fn color_mode() -> ColorMode {
    mode_from(personalize_value(w!("SystemUsesLightTheme")))
}

const fn mode_from(uses_light_theme: Option<u32>) -> ColorMode {
    match uses_light_theme {
        Some(0) | None => ColorMode::Dark,
        Some(_) => ColorMode::Light,
    }
}

fn transparency_enabled() -> bool {
    personalize_value(w!("EnableTransparency")).is_none_or(|value| value != 0)
}

fn personalize_value(name: PCWSTR) -> Option<u32> {
    let mut value: u32 = 0;
    let mut size = u32::try_from(size_of::<u32>()).unwrap_or_default();
    // SAFETY: the key name is a static string, `name` is a static string from the callers, and
    // `value` and `size` describe a buffer large enough for the requested DWORD.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            name,
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&raw mut size),
        )
    };
    status.is_ok().then_some(value)
}

fn energy_saver_on() -> bool {
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: `status` is a valid out pointer owned by this frame.
    let read = unsafe { GetSystemPowerStatus(&raw mut status) };
    read.is_ok() && status.SystemStatusFlag == ENERGY_SAVER_ON
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_taskbar_follows_the_windows_mode_and_defaults_to_dark() {
        assert_eq!(mode_from(Some(1)), ColorMode::Light);
        assert_eq!(mode_from(Some(0)), ColorMode::Dark);
        assert_eq!(mode_from(None), ColorMode::Dark);
    }
}
