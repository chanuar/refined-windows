use std::fmt::{self, Write as _};

const SHORTEST_PASSWORD: usize = 8;
const LONGEST_PASSWORD: usize = 63;
const KEY_DIGITS: usize = 64;

/// How a network protects itself, as far as joining it from the panel goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Security {
    Open,
    EnhancedOpen,
    Wpa {
        tkip: bool,
    },
    Wpa2 {
        tkip: bool,
    },
    Wpa3,
    /// Accounts, certificates or old keys, which only Windows asks for.
    Other,
}

impl Security {
    pub(crate) const fn needs_password(self) -> bool {
        matches!(self, Self::Wpa { .. } | Self::Wpa2 { .. } | Self::Wpa3)
    }

    const fn authentication(self) -> Option<&'static str> {
        match self {
            Self::Open => Some("open"),
            Self::EnhancedOpen => Some("OWE"),
            Self::Wpa { .. } => Some("WPAPSK"),
            Self::Wpa2 { .. } => Some("WPA2PSK"),
            Self::Wpa3 => Some("WPA3SAE"),
            Self::Other => None,
        }
    }

    const fn encryption(self) -> &'static str {
        match self {
            Self::Open => "none",
            Self::Wpa { tkip: true } | Self::Wpa2 { tkip: true } => "TKIP",
            _ => "AES",
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Password(String);

impl Password {
    /// `None` when no network could have it.
    pub(crate) fn new(text: &str) -> Option<Self> {
        let printable = text.bytes().all(|byte| (b' '..=b'~').contains(&byte));
        let is_phrase = printable && (SHORTEST_PASSWORD..=LONGEST_PASSWORD).contains(&text.len());
        (is_phrase || is_key(text)).then(|| Self(text.to_owned()))
    }

    fn kind(&self) -> &'static str {
        if is_key(&self.0) {
            "networkKey"
        } else {
            "passPhrase"
        }
    }
}

impl fmt::Debug for Password {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Password")
    }
}

fn is_key(text: &str) -> bool {
    text.len() == KEY_DIGITS && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// The description of a network that Windows takes to join it.
pub(crate) fn profile(
    name: &str,
    ssid: &[u8],
    security: Security,
    password: Option<&Password>,
) -> Option<String> {
    let authentication = security.authentication()?;
    if security.needs_password() != password.is_some() {
        return None;
    }
    let encryption = security.encryption();
    let name = escaped(name);
    let ssid = ssid.iter().fold(String::new(), |mut digits, byte| {
        let _written = write!(digits, "{byte:02X}");
        digits
    });
    let also_older = if security == Security::Wpa3 {
        r#"<transitionMode xmlns="http://www.microsoft.com/networking/WLAN/profile/v4">true</transitionMode>"#
    } else {
        ""
    };
    let key = password.map_or_else(String::new, |password| {
        format!(
            "<sharedKey><keyType>{}</keyType><protected>false</protected><keyMaterial>{}</keyMaterial></sharedKey>",
            password.kind(),
            escaped(&password.0)
        )
    });
    Some(format!(
        r#"<?xml version="1.0"?><WLANProfile xmlns="http://www.microsoft.com/networking/WLAN/profile/v1"><name>{name}</name><SSIDConfig><SSID><hex>{ssid}</hex></SSID></SSIDConfig><connectionType>ESS</connectionType><connectionMode>auto</connectionMode><MSM><security><authEncryption><authentication>{authentication}</authentication><encryption>{encryption}</encryption><useOneX>false</useOneX>{also_older}</authEncryption>{key}</security></MSM></WLANProfile>"#
    ))
}

fn escaped(text: &str) -> String {
    text.chars()
        .filter(|character| !character.is_control())
        .fold(String::new(), |mut safe, character| {
            match character {
                '&' => safe.push_str("&amp;"),
                '<' => safe.push_str("&lt;"),
                '>' => safe.push_str("&gt;"),
                '"' => safe.push_str("&quot;"),
                '\'' => safe.push_str("&apos;"),
                other => safe.push(other),
            }
            safe
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_passwords_that_a_network_can_have_are_taken() {
        assert!(Password::new("1234567").is_none());
        assert!(Password::new("12345678").is_some());
        assert!(Password::new(&"a".repeat(63)).is_some());
        assert!(Password::new(&"g".repeat(64)).is_none());
        assert!(Password::new("contraseña").is_none());
        let key = Password::new(&"0f".repeat(32)).unwrap();
        assert_eq!(key.kind(), "networkKey");
    }

    #[test]
    fn a_password_is_never_written_when_debugging() {
        let password = Password::new("very secret").unwrap();
        assert_eq!(format!("{password:?}"), "Password");
    }

    #[test]
    fn names_and_passwords_cannot_change_the_profile() {
        let password = Password::new("<a>&\"b'c</a>").unwrap();
        let security = Security::Wpa2 { tkip: false };
        let text = profile("Tom & <Co>", b"Tom", security, Some(&password)).unwrap();
        assert!(text.contains("<name>Tom &amp; &lt;Co&gt;</name>"));
        assert!(text.contains("<hex>546F6D</hex>"));
        assert!(text.contains("&lt;a&gt;&amp;&quot;b&apos;c&lt;/a&gt;"));
    }

    #[test]
    fn a_profile_has_a_password_only_when_its_network_does() {
        let password = Password::new("12345678").unwrap();
        assert!(profile("A", b"A", Security::Open, Some(&password)).is_none());
        assert!(profile("A", b"A", Security::Wpa3, None).is_none());
        assert!(profile("A", b"A", Security::Other, None).is_none());
        let open = profile("A", b"A", Security::Open, None).unwrap();
        assert!(!open.contains("sharedKey"));
    }
}
