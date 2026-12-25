use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::core::w;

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

fn transparency_enabled() -> bool {
    let mut value: u32 = 1;
    let mut size = u32::try_from(size_of::<u32>()).unwrap_or_default();
    // SAFETY: the key and value names are static strings, and `value` and `size` describe a
    // buffer large enough for the requested DWORD.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("EnableTransparency"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&raw mut size),
        )
    };
    status.is_err() || value != 0
}

fn energy_saver_on() -> bool {
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: `status` is a valid out pointer owned by this frame.
    let read = unsafe { GetSystemPowerStatus(&raw mut status) };
    read.is_ok() && status.SystemStatusFlag == ENERGY_SAVER_ON
}
