use crate::error::NetError;

#[derive(Debug, Clone, Copy)]
pub struct Header<'a> {
    pub name: &'a str,
    pub value: &'a str,
}

impl<'a> Header<'a> {
    pub const fn new(name: &'a str, value: &'a str) -> Self {
        Self { name, value }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Request<'a> {
    pub host: &'a str,
    pub path: &'a str,
    pub headers: &'a [Header<'a>],
    pub body: &'a [u8],
    pub response_headers: &'a [&'a str],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl RawResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(present, _)| present.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

pub(crate) fn header_block(headers: &[Header<'_>]) -> Result<Vec<u16>, NetError> {
    let mut block = String::new();
    for header in headers {
        if !is_valid_name(header.name) || !is_valid_value(header.value) {
            return Err(NetError::InvalidHeader {
                name: header.name.escape_debug().to_string(),
            });
        }
        block.push_str(header.name);
        block.push_str(": ");
        block.push_str(header.value);
        block.push_str("\r\n");
    }
    Ok(block.encode_utf16().collect())
}

fn is_valid_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_graphic() && byte != b':')
}

fn is_valid_value(value: &str) -> bool {
    !value.contains(['\r', '\n', '\0'])
}

pub(crate) fn null_terminated(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decoded(block: &[u16]) -> String {
        String::from_utf16(block).unwrap()
    }

    #[test]
    fn headers_are_joined_with_crlf() {
        let block = header_block(&[
            Header::new("Content-Type", "application/json"),
            Header::new("Accept", "application/json"),
        ])
        .unwrap();
        assert_eq!(
            decoded(&block),
            "Content-Type: application/json\r\nAccept: application/json\r\n"
        );
    }

    #[test]
    fn no_headers_give_an_empty_block() {
        assert_eq!(header_block(&[]).unwrap(), Vec::<u16>::new());
    }

    #[test]
    fn a_value_with_a_line_break_is_rejected_without_echoing_it() {
        let error = header_block(&[Header::new(
            "Authorization",
            "bearer invented\r\nX-Injected: 1",
        )])
        .unwrap_err();
        assert_eq!(
            error,
            NetError::InvalidHeader {
                name: "Authorization".to_owned()
            }
        );
        assert!(!error.to_string().contains("invented"));
    }

    #[test]
    fn names_with_separators_or_spaces_are_rejected() {
        for name in ["", "X Header", "X:Header", "X\nHeader"] {
            assert!(
                header_block(&[Header::new(name, "1")]).is_err(),
                "{name:?} should be rejected"
            );
        }
    }

    #[test]
    fn wide_strings_end_with_a_null() {
        assert_eq!(null_terminated("ab"), [u16::from(b'a'), u16::from(b'b'), 0]);
    }

    #[test]
    fn response_headers_are_found_ignoring_case() {
        let response = RawResponse {
            status: 200,
            headers: vec![("x-ratelimit-remaining".to_owned(), "4999".to_owned())],
            body: Vec::new(),
        };
        assert_eq!(response.header("X-RateLimit-Remaining"), Some("4999"));
        assert_eq!(response.header("x-ratelimit-reset"), None);
    }
}
