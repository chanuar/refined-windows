use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    major: u32,
    minor: u32,
    patch: u32,
}

impl Version {
    /// Reads `0.7.0` and `v0.7.0`. Previews such as `0.7.0-beta` are not versions to offer.
    pub fn parse(text: &str) -> Option<Self> {
        let mut numbers = text
            .strip_prefix('v')
            .unwrap_or(text)
            .split('.')
            .map(number);
        let version = Self {
            major: numbers.next()??,
            minor: numbers.next()??,
            patch: numbers.next()??,
        };
        numbers.next().is_none().then_some(version)
    }
}

fn number(text: &str) -> Option<u32> {
    text.bytes()
        .all(|byte| byte.is_ascii_digit())
        .then(|| text.parse().ok())
        .flatten()
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_of_a_tag_is_read_with_and_without_its_letter() {
        for text in ["v0.6.2", "0.6.2"] {
            assert_eq!(Version::parse(text).expect("version").to_string(), "0.6.2");
        }
    }

    #[test]
    fn versions_are_compared_by_number_and_not_by_text() {
        let version = |text| Version::parse(text).expect("version");
        assert!(version("0.10.0") > version("0.9.9"));
        assert!(version("1.0.0") > version("0.99.99"));
        assert!(version("0.6.2") > version("0.6.1"));
    }

    #[test]
    fn anything_else_is_not_a_version() {
        for text in [
            "",
            "v",
            "0.6",
            "0.6.2.1",
            "0.6.2-beta",
            "0.+6.2",
            "0..2",
            "latest",
        ] {
            assert_eq!(Version::parse(text), None, "{text}");
        }
    }
}
