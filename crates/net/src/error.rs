use std::{error::Error, fmt};

use windows::core::HRESULT;

const WIN32_FACILITY_MASK: u32 = 0xFFFF_0000;
const WIN32_FACILITY_ERROR: u32 = 0x8007_0000;
const WIN32_CODE_MASK: u32 = 0x0000_FFFF;
const NAME_NOT_RESOLVED: u32 = 12007;
const CANNOT_CONNECT: u32 = 12029;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    OpenSession,
    SetTimeouts,
    RefuseRedirects,
    Connect,
    OpenRequest,
    SendRequest,
    ReceiveResponse,
    ReadStatus,
    ReadHeader,
    QueryBody,
    ReadBody,
}

impl Step {
    const fn describe(self) -> &'static str {
        match self {
            Self::OpenSession => "open a WinHTTP session",
            Self::SetTimeouts => "set the network timeouts",
            Self::RefuseRedirects => "turn off redirects",
            Self::Connect => "connect to the server",
            Self::OpenRequest => "prepare the request",
            Self::SendRequest => "send the request",
            Self::ReceiveResponse => "receive the response",
            Self::ReadStatus => "read the response status",
            Self::ReadHeader => "read a response header",
            Self::QueryBody => "check for more response data",
            Self::ReadBody => "read the response body",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetError {
    Win32 { step: Step, code: u32 },
    InvalidHeader { name: String },
    RequestTooLarge { bytes: usize },
    ResponseTooLarge { limit: usize },
    InvalidStatus(u32),
}

impl NetError {
    pub(crate) fn win32(step: Step, error: &windows::core::Error) -> Self {
        Self::Win32 {
            step,
            code: win32_code(error.code()),
        }
    }

    pub(crate) fn last_win32(step: Step) -> Self {
        Self::win32(step, &windows::core::Error::from_thread())
    }
}

impl NetError {
    /// Whether this PC could not find the server at all, rather than failing halfway.
    pub(crate) const fn is_offline(&self) -> bool {
        matches!(
            self,
            Self::Win32 {
                code: NAME_NOT_RESOLVED | CANNOT_CONNECT,
                ..
            }
        )
    }
}

pub(crate) fn win32_code(result: HRESULT) -> u32 {
    let bits = result.0.cast_unsigned();
    if bits & WIN32_FACILITY_MASK == WIN32_FACILITY_ERROR {
        bits & WIN32_CODE_MASK
    } else {
        bits
    }
}

fn known_cause(code: u32) -> Option<&'static str> {
    match code {
        12002 => Some("the request timed out"),
        NAME_NOT_RESOLVED => Some("the server name could not be resolved"),
        CANNOT_CONNECT => Some("the connection could not be established"),
        12030 => Some("the connection was closed"),
        12175 => Some("the secure connection failed"),
        _ => None,
    }
}

impl fmt::Display for NetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Win32 { step, code } => {
                write!(f, "Could not {} (Win32 error {code}", step.describe())?;
                if let Some(cause) = known_cause(*code) {
                    write!(f, ": {cause}")?;
                }
                f.write_str("). Check your internet connection.")
            }
            Self::InvalidHeader { name } => {
                write!(f, "The request header `{name}` is not a valid HTTP header.")
            }
            Self::RequestTooLarge { bytes } => {
                write!(f, "The request body of {bytes} bytes is too large to send.")
            }
            Self::ResponseTooLarge { limit } => {
                write!(f, "The response was larger than the {limit} byte limit.")
            }
            Self::InvalidStatus(status) => {
                write!(
                    f,
                    "The server answered with an invalid HTTP status {status}."
                )
            }
        }
    }
}

impl Error for NetError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn win32_failures_give_the_plain_error_code() {
        let timeout = HRESULT(0x8007_2EE2_u32.cast_signed());
        assert_eq!(win32_code(timeout), 12002);
    }

    #[test]
    fn other_failures_keep_the_whole_result() {
        let unexpected = HRESULT(0x8000_FFFF_u32.cast_signed());
        assert_eq!(win32_code(unexpected), 0x8000_FFFF);
    }

    #[test]
    fn known_error_codes_explain_the_cause() {
        let error = NetError::Win32 {
            step: Step::SendRequest,
            code: 12002,
        };
        assert_eq!(
            error.to_string(),
            "Could not send the request (Win32 error 12002: the request timed out). Check your internet connection."
        );
    }

    #[test]
    fn unknown_error_codes_are_still_shown() {
        let error = NetError::Win32 {
            step: Step::Connect,
            code: 5,
        };
        assert_eq!(
            error.to_string(),
            "Could not connect to the server (Win32 error 5). Check your internet connection."
        );
    }
}
