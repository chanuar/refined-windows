use std::path::{Path, PathBuf};

use windows::Data::Xml::Dom::XmlDocument;
use windows::UI::Notifications::{
    NotificationSetting, ToastNotification, ToastNotificationManager, ToastNotificationMode,
    ToastNotifier,
};
use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW};
use windows::Win32::UI::Shell::{QUNS_ACCEPTS_NOTIFICATIONS, SHQueryUserNotificationState};
use windows::core::{HSTRING, PCWSTR, w};

use crate::card_scenes::UsageAlert;
use crate::paths;

pub(crate) const APP_ID: &str = "chanuar.RefinedWindows";
pub(crate) const APP_ID_KEY: PCWSTR = w!(r"Software\Classes\AppUserModelId\chanuar.RefinedWindows");
const DISPLAY_NAME: &str = "Refined Windows";
const LOGO: Asset = Asset {
    file_name: "logo.png",
    bytes: include_bytes!("../assets/logo.png"),
};
const WARNING_RING: Asset = Asset {
    file_name: "alert-warning.png",
    bytes: include_bytes!("../assets/alert-warning.png"),
};
const CRITICAL_RING: Asset = Asset {
    file_name: "alert-critical.png",
    bytes: include_bytes!("../assets/alert-critical.png"),
};

struct Asset {
    file_name: &'static str,
    bytes: &'static [u8],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Popup {
    Shown,
    OnlyInHistory,
}

pub(crate) fn show_usage(
    folder: &Path,
    toast: &UsageAlert,
    popup: Popup,
) -> windows::core::Result<()> {
    let logo = written_asset(folder, &LOGO);
    register_app_id(logo.as_deref())?;
    let ring = if toast.critical {
        &CRITICAL_RING
    } else {
        &WARNING_RING
    };
    let image = written_asset(folder, ring);
    show(&usage_xml(toast, image.as_deref()), popup)
}

pub(crate) fn show_message(title: &str, body: &str, popup: Popup) -> windows::core::Result<()> {
    let logo = paths::data_folder()
        .ok()
        .and_then(|folder| written_asset(&folder, &LOGO));
    register_app_id(logo.as_deref())?;
    show(&message_xml(title, body), popup)
}

fn show(xml: &str, popup: Popup) -> windows::core::Result<()> {
    let content = XmlDocument::new()?;
    content.LoadXml(&HSTRING::from(xml))?;
    let toast = ToastNotification::CreateToastNotification(&content)?;
    toast.SetSuppressPopup(popup == Popup::OnlyInHistory)?;
    notifier()?.Show(&toast)
}

fn notifier() -> windows::core::Result<ToastNotifier> {
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_ID))
}

pub(crate) fn popups_are_welcome() -> bool {
    screen_is_free() && do_not_disturb_is_off() && app_may_notify()
}

fn screen_is_free() -> bool {
    // SAFETY: the call takes no input and returns the state by value.
    unsafe { SHQueryUserNotificationState() }.is_ok_and(|state| state == QUNS_ACCEPTS_NOTIFICATIONS)
}

fn do_not_disturb_is_off() -> bool {
    ToastNotificationManager::GetDefault()
        .and_then(|manager| manager.NotificationMode())
        .map_or(true, |mode| mode == ToastNotificationMode::Unrestricted)
}

fn app_may_notify() -> bool {
    notifier()
        .and_then(|notifier| notifier.Setting())
        .map_or(true, |setting| setting == NotificationSetting::Enabled)
}

fn written_asset(folder: &Path, asset: &Asset) -> Option<PathBuf> {
    let path = folder.join(asset.file_name);
    let current = std::fs::read(&path).is_ok_and(|bytes| bytes == asset.bytes);
    if !current {
        std::fs::write(&path, asset.bytes).ok()?;
    }
    Some(path)
}

fn register_app_id(icon: Option<&Path>) -> windows::core::Result<()> {
    set_app_id_value(w!("DisplayName"), DISPLAY_NAME)?;
    if let Some(icon) = icon {
        set_app_id_value(w!("IconUri"), &icon.display().to_string())?;
    }
    Ok(())
}

fn set_app_id_value(name: PCWSTR, value: &str) -> windows::core::Result<()> {
    let wide: Vec<u16> = value.encode_utf16().chain([0]).collect();
    let size_in_bytes = u32::try_from(size_of_val(wide.as_slice()))
        .map_err(|_| windows::core::Error::from_hresult(E_INVALIDARG))?;
    // SAFETY: `wide` is a NUL-terminated UTF-16 buffer that outlives the call, and
    // `size_in_bytes` is its exact size. The key and value names are static strings.
    let status = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            APP_ID_KEY,
            name,
            REG_SZ.0,
            Some(wide.as_ptr().cast()),
            size_in_bytes,
        )
    };
    status.ok()
}

fn usage_xml(toast: &UsageAlert, image: Option<&Path>) -> String {
    let image = image.map_or_else(String::new, |path| {
        format!(
            r#"<image placement="appLogoOverride" hint-crop="circle" src="{}"/>"#,
            escape_xml(&file_uri(path))
        )
    });
    format!(
        r#"<toast><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text>{image}<progress value="{:.3}" valueStringOverride="{}" status="{}"/></binding></visual></toast>"#,
        escape_xml(&toast.title),
        escape_xml(&toast.reset),
        toast.fraction.clamp(0.0, 1.0),
        escape_xml(&toast.used),
        escape_xml(&toast.window_label),
    )
}

fn message_xml(title: &str, body: &str) -> String {
    format!(
        r#"<toast><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual></toast>"#,
        escape_xml(title),
        escape_xml(body)
    )
}

fn file_uri(path: &Path) -> String {
    let path = path
        .display()
        .to_string()
        .replace('\\', "/")
        .replace('%', "%25")
        .replace('#', "%23");
    format!("file:///{path}")
}

fn escape_xml(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            other => escaped.push(other),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;
    use refined_windows_core::alerts::Service;

    fn sample() -> UsageAlert {
        UsageAlert {
            service: Service::Codex,
            title: "Codex al 83%".to_owned(),
            window_label: "Ventana de 5 horas".to_owned(),
            fraction: 0.83,
            used: "83% usado".to_owned(),
            reset: "Se reinicia a las 15:54, dentro de 2 h 10 min".to_owned(),
            critical: false,
        }
    }

    #[test]
    fn markup_in_the_text_is_escaped() {
        assert_eq!(
            escape_xml(r#"<b>"Codex" & 'Claude'</b>"#),
            "&lt;b&gt;&quot;Codex&quot; &amp; &apos;Claude&apos;&lt;/b&gt;"
        );
    }

    #[test]
    fn the_usage_toast_has_a_title_a_ring_and_a_progress_bar() {
        let xml = usage_xml(&sample(), Some(Path::new(r"C:\Data\alert-warning.png")));
        assert!(xml.contains(
            "<text>Codex al 83%</text><text>Se reinicia a las 15:54, dentro de 2 h 10 min</text>"
        ));
        assert!(xml.contains(r#"src="file:///C:/Data/alert-warning.png""#));
        assert!(xml.contains(r#"<progress value="0.830" valueStringOverride="83% usado" status="Ventana de 5 horas"/>"#));
    }

    #[test]
    fn a_message_toast_holds_the_title_and_body_in_order() {
        assert_eq!(
            message_xml("No se pudo usar Ctrl+Alt+B", "Elige otro"),
            r#"<toast><visual><binding template="ToastGeneric"><text>No se pudo usar Ctrl+Alt+B</text><text>Elige otro</text></binding></visual></toast>"#
        );
    }

    #[test]
    fn a_folder_with_special_characters_still_gives_an_address() {
        assert_eq!(
            file_uri(Path::new(r"C:\100% #1\alert.png")),
            "file:///C:/100%25 %231/alert.png"
        );
    }

    #[test]
    fn the_usage_toast_works_without_an_image() {
        assert!(!usage_xml(&sample(), None).contains("<image"));
    }

    #[test]
    fn the_progress_stays_between_empty_and_full() {
        let over = UsageAlert {
            fraction: 1.4,
            ..sample()
        };
        assert!(usage_xml(&over, None).contains(r#"value="1.000""#));
    }

    #[test]
    fn usage_xml_loads_as_a_document() {
        let tricky = UsageAlert {
            title: "<&>".to_owned(),
            reset: "\"'".to_owned(),
            ..sample()
        };
        let content = XmlDocument::new().expect("XML document");
        content
            .LoadXml(&HSTRING::from(usage_xml(&tricky, None)))
            .expect("escaped text keeps the XML valid");
    }
}
