use windows::UI::ViewManagement::UISettings;
use windows::Win32::Graphics::Gdi::{
    COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_HOTLIGHT, COLOR_WINDOW, COLOR_WINDOWTEXT,
    GetSysColor, SYS_COLOR_INDEX,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::{PCWSTR, w};

use refined_windows_core::scene::{Color, ColorMode, ContrastColors};

const ENERGY_SAVER_ON: u8 = 1;
const NORMAL_TEXT_PERCENT: u32 = 100;
const LARGEST_TEXT_PERCENT: u32 = 225;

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
            Self::FollowSystem
                if transparency_enabled() && !energy_saver_on() && !high_contrast_on() =>
            {
                Look::Glass
            }
            Self::FollowSystem | Self::AlwaysSolid => Look::Solid,
        }
    }
}

pub(crate) fn color_mode() -> ColorMode {
    if high_contrast_on() {
        return ColorMode::Contrast(contrast_colors());
    }
    mode_from(personalize_value(w!("SystemUsesLightTheme")))
}

const fn mode_from(uses_light_theme: Option<u32>) -> ColorMode {
    match uses_light_theme {
        Some(0) | None => ColorMode::Dark,
        Some(_) => ColorMode::Light,
    }
}

pub(crate) fn text_percent() -> u32 {
    UISettings::new()
        .and_then(|settings| settings.TextScaleFactor())
        .map_or(NORMAL_TEXT_PERCENT, percent_from)
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to a small positive range before the cast"
)]
fn percent_from(factor: f64) -> u32 {
    let percent = (factor * 100.0).round();
    percent.clamp(NORMAL_TEXT_PERCENT.into(), LARGEST_TEXT_PERCENT.into()) as u32
}

fn high_contrast_on() -> bool {
    let size = u32::try_from(size_of::<HIGHCONTRASTW>()).unwrap_or_default();
    let mut contrast = HIGHCONTRASTW {
        cbSize: size,
        ..Default::default()
    };
    // SAFETY: `contrast` is a structure of the announced size, owned by this frame.
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            size,
            Some((&raw mut contrast).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS::default(),
        )
    };
    read.is_ok() && contrast.dwFlags.contains(HCF_HIGHCONTRASTON)
}

fn contrast_colors() -> ContrastColors {
    ContrastColors {
        background: system_color(COLOR_WINDOW),
        text: system_color(COLOR_WINDOWTEXT),
        accent: system_color(COLOR_HIGHLIGHT),
        on_accent: system_color(COLOR_HIGHLIGHTTEXT),
        link: system_color(COLOR_HOTLIGHT),
    }
}

fn system_color(index: SYS_COLOR_INDEX) -> Color {
    // SAFETY: GetSysColor only takes a plain index and returns a value.
    color_from(unsafe { GetSysColor(index) })
}

const fn color_from(colorref: u32) -> Color {
    let [red, green, blue, _] = colorref.to_le_bytes();
    Color::rgb(red, green, blue)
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

    #[test]
    fn windows_colors_keep_red_in_the_lowest_byte() {
        assert_eq!(color_from(0x0033_2211), Color::rgb(0x11, 0x22, 0x33));
    }

    #[test]
    fn the_text_size_is_a_percentage_within_the_range_of_windows() {
        assert_eq!(percent_from(1.0), 100);
        assert_eq!(percent_from(1.25), 125);
        assert_eq!(percent_from(2.25), 225);
        assert_eq!(percent_from(0.0), 100);
        assert_eq!(percent_from(9.0), 225);
    }
}
