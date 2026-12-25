use windows::Data::Xml::Dom::XmlDocument;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW};
use windows::core::{HSTRING, PCWSTR, w};

const APP_ID: &str = "RefinedWindows.App";
const APP_ID_KEY: PCWSTR = w!(r"Software\Classes\AppUserModelId\RefinedWindows.App");
const DISPLAY_NAME: &str = "Refined Windows";

pub(crate) fn show(title: &str, body: &str) -> windows::core::Result<()> {
    register_app_id()?;
    let content = XmlDocument::new()?;
    content.LoadXml(&HSTRING::from(toast_xml(title, body)))?;
    let toast = ToastNotification::CreateToastNotification(&content)?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_ID))?.Show(&toast)
}

fn register_app_id() -> windows::core::Result<()> {
    let display_name: Vec<u16> = DISPLAY_NAME.encode_utf16().chain([0]).collect();
    let size_in_bytes = u32::try_from(size_of_val(display_name.as_slice()))
        .map_err(|_| windows::core::Error::from_hresult(E_INVALIDARG))?;
    // SAFETY: `display_name` is a NUL-terminated UTF-16 buffer that outlives the call, and
    // `size_in_bytes` is its exact size. The key and value names are static strings.
    let status = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            APP_ID_KEY,
            w!("DisplayName"),
            REG_SZ.0,
            Some(display_name.as_ptr().cast()),
            size_in_bytes,
        )
    };
    status.ok()
}

fn toast_xml(title: &str, body: &str) -> String {
    format!(
        r#"<toast><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual></toast>"#,
        escape_xml(title),
        escape_xml(body)
    )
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

    #[test]
    fn markup_in_the_text_is_escaped() {
        assert_eq!(
            escape_xml(r#"<b>"Codex" & 'Claude'</b>"#),
            "&lt;b&gt;&quot;Codex&quot; &amp; &apos;Claude&apos;&lt;/b&gt;"
        );
    }

    #[test]
    fn toast_xml_holds_the_title_and_body_in_order() {
        assert_eq!(
            toast_xml("Límite al 80 %", "Quedan 2 h"),
            r#"<toast><visual><binding template="ToastGeneric"><text>Límite al 80 %</text><text>Quedan 2 h</text></binding></visual></toast>"#
        );
    }

    #[test]
    fn toast_xml_loads_as_a_document() {
        let content = XmlDocument::new().expect("XML document");
        content
            .LoadXml(&HSTRING::from(toast_xml("<&>", "\"'")))
            .expect("escaped text keeps the XML valid");
    }

    #[test]
    #[ignore = "shows a real notification on the desktop"]
    fn shows_a_test_notification() {
        show(
            "Prueba de Refined Windows",
            "Si ves esto, los avisos funcionan.",
        )
        .expect("toast shown");
    }
}
