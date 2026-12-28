use std::{ffi::c_void, ptr, time::Duration};

use windows::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER;
use windows::Win32::Networking::WinHttp::{
    ERROR_WINHTTP_HEADER_NOT_FOUND, INTERNET_DEFAULT_HTTPS_PORT,
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_OPTION_REDIRECT_POLICY,
    WINHTTP_OPTION_REDIRECT_POLICY_NEVER, WINHTTP_QUERY_CUSTOM, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_STATUS_CODE, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts,
};
use windows::core::{PCWSTR, w};

use crate::body::BodyBuffer;
use crate::error::{NetError, Step, win32_code};
use crate::handle::InternetHandle;
use crate::request::{RawResponse, Request, header_block, null_terminated};

const RESPONSE_LIMIT: usize = 8 * 1024 * 1024;

const SYNCHRONOUS: u32 = 0;
const U32_BYTES: u32 = u32::BITS / 8;

pub struct WinHttpSession {
    handle: InternetHandle,
}

impl WinHttpSession {
    pub fn open(user_agent: &str, timeout: Duration) -> Result<Self, NetError> {
        let agent = null_terminated(user_agent);
        // SAFETY: `agent` is a null-terminated UTF-16 string that outlives the call, and null
        // proxy names are allowed with automatic proxy detection.
        let raw = unsafe {
            WinHttpOpen(
                PCWSTR(agent.as_ptr()),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                SYNCHRONOUS,
            )
        };
        let handle = InternetHandle::from_raw(raw, Step::OpenSession)?;
        let milliseconds = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
        // SAFETY: `handle` is an open session handle owned by this frame.
        unsafe {
            WinHttpSetTimeouts(
                handle.as_raw(),
                milliseconds,
                milliseconds,
                milliseconds,
                milliseconds,
            )
        }
        .map_err(|error| NetError::win32(Step::SetTimeouts, &error))?;
        refuse_redirects(&handle)?;
        Ok(Self { handle })
    }

    pub fn get(&self, request: &Request<'_>) -> Result<RawResponse, NetError> {
        self.exchange(w!("GET"), request)
    }

    pub fn post(&self, request: &Request<'_>) -> Result<RawResponse, NetError> {
        self.exchange(w!("POST"), request)
    }

    fn exchange(&self, method: PCWSTR, request: &Request<'_>) -> Result<RawResponse, NetError> {
        let connection = self.connect(request.host)?;
        let handle = open_request(&connection, method, request.path)?;
        send(&handle, request)?;
        // SAFETY: `handle` is an open request handle whose request was sent above.
        unsafe { WinHttpReceiveResponse(handle.as_raw(), ptr::null_mut()) }
            .map_err(|error| NetError::win32(Step::ReceiveResponse, &error))?;
        let status = read_status(&handle)?;
        let mut headers = Vec::new();
        for name in request.response_headers {
            if let Some(value) = read_custom_header(&handle, name)? {
                headers.push(((*name).to_owned(), value));
            }
        }
        let body = read_body(&handle, RESPONSE_LIMIT)?;
        Ok(RawResponse {
            status,
            headers,
            body,
        })
    }

    fn connect(&self, host: &str) -> Result<InternetHandle, NetError> {
        let host = null_terminated(host);
        // SAFETY: the session handle is open for the lifetime of `self` and `host` is a
        // null-terminated UTF-16 string that outlives the call.
        let raw = unsafe {
            WinHttpConnect(
                self.handle.as_raw(),
                PCWSTR(host.as_ptr()),
                INTERNET_DEFAULT_HTTPS_PORT,
                0,
            )
        };
        InternetHandle::from_raw(raw, Step::Connect)
    }
}

fn refuse_redirects(session: &InternetHandle) -> Result<(), NetError> {
    let policy = WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_ne_bytes();
    // SAFETY: `session` is an open session handle and `policy` holds the u32 the option takes.
    unsafe {
        WinHttpSetOption(
            Some(session.as_raw().cast_const()),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(&policy),
        )
    }
    .map_err(|error| NetError::win32(Step::RefuseRedirects, &error))
}

fn open_request(
    connection: &InternetHandle,
    method: PCWSTR,
    path: &str,
) -> Result<InternetHandle, NetError> {
    let path = null_terminated(path);
    // SAFETY: `connection` is an open connection handle, `method` is a static string, `path` is a
    // null-terminated UTF-16 string that outlives the call, and null version, referrer and accept
    // types are allowed.
    let raw = unsafe {
        WinHttpOpenRequest(
            connection.as_raw(),
            method,
            PCWSTR(path.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            ptr::null(),
            WINHTTP_FLAG_SECURE,
        )
    };
    InternetHandle::from_raw(raw, Step::OpenRequest)
}

fn send(handle: &InternetHandle, request: &Request<'_>) -> Result<(), NetError> {
    let length = u32::try_from(request.body.len()).map_err(|_| NetError::RequestTooLarge {
        bytes: request.body.len(),
    })?;
    let headers = header_block(request.headers)?;
    let body = (!request.body.is_empty()).then(|| request.body.as_ptr().cast::<c_void>());
    let header_block = (!headers.is_empty()).then_some(headers.as_slice());
    // SAFETY: `handle` is an open request handle, and `headers` and the body slice stay alive and
    // unchanged for the whole synchronous call; `length` is the body's exact size. An empty block
    // is passed as null because WinHTTP reads a zero length as "null-terminated".
    let sent =
        unsafe { WinHttpSendRequest(handle.as_raw(), header_block, body, length, length, 0) };
    drop(headers);
    sent.map_err(|error| NetError::win32(Step::SendRequest, &error))
}

fn read_status(handle: &InternetHandle) -> Result<u16, NetError> {
    let mut status = 0_u32;
    let mut length = U32_BYTES;
    // SAFETY: the number flag makes WinHTTP write one u32 into `status`, whose size is given in
    // `length`; both live on this frame.
    unsafe {
        WinHttpQueryHeaders(
            handle.as_raw(),
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&raw mut status).cast()),
            &raw mut length,
            ptr::null_mut(),
        )
    }
    .map_err(|error| NetError::win32(Step::ReadStatus, &error))?;
    u16::try_from(status).map_err(|_| NetError::InvalidStatus(status))
}

fn read_custom_header(handle: &InternetHandle, name: &str) -> Result<Option<String>, NetError> {
    let name = null_terminated(name);
    let mut length = 0_u32;
    // SAFETY: with no buffer and a zero length WinHTTP only writes the needed size to `length`;
    // `name` is a null-terminated UTF-16 string that outlives the call.
    let probe = unsafe {
        WinHttpQueryHeaders(
            handle.as_raw(),
            WINHTTP_QUERY_CUSTOM,
            PCWSTR(name.as_ptr()),
            None,
            &raw mut length,
            ptr::null_mut(),
        )
    };
    match probe.map_err(|error| win32_code(error.code())) {
        Ok(()) => return Ok(Some(String::new())),
        Err(ERROR_WINHTTP_HEADER_NOT_FOUND) => return Ok(None),
        Err(code) if code == ERROR_INSUFFICIENT_BUFFER.0 => {}
        Err(code) => {
            return Err(NetError::Win32 {
                step: Step::ReadHeader,
                code,
            });
        }
    }
    let mut value = vec![0_u16; usize::try_from(length.div_ceil(2)).unwrap_or(0)];
    let mut length = u32::try_from(value.len() * 2).unwrap_or(0);
    // SAFETY: `value` holds `length` bytes, the size WinHTTP asked for, and outlives the call.
    unsafe {
        WinHttpQueryHeaders(
            handle.as_raw(),
            WINHTTP_QUERY_CUSTOM,
            PCWSTR(name.as_ptr()),
            Some(value.as_mut_ptr().cast()),
            &raw mut length,
            ptr::null_mut(),
        )
    }
    .map_err(|error| NetError::win32(Step::ReadHeader, &error))?;
    Ok(Some(decode_header_value(&value, length)))
}

fn decode_header_value(buffer: &[u16], length_in_bytes: u32) -> String {
    let units = usize::try_from(length_in_bytes / 2)
        .unwrap_or(usize::MAX)
        .min(buffer.len());
    String::from_utf16_lossy(&buffer[..units])
}

fn read_body(handle: &InternetHandle, limit: usize) -> Result<Vec<u8>, NetError> {
    let mut body = BodyBuffer::with_limit(limit);
    loop {
        let mut available = 0_u32;
        // SAFETY: `handle` is an open request handle whose response headers were received, and
        // `available` lives on this frame.
        unsafe { WinHttpQueryDataAvailable(handle.as_raw(), &raw mut available) }
            .map_err(|error| NetError::win32(Step::QueryBody, &error))?;
        if available == 0 {
            return Ok(body.into_bytes());
        }
        let chunk_size = usize::try_from(available).unwrap_or(usize::MAX);
        let chunk = body.next_chunk(chunk_size)?;
        let mut read = 0_u32;
        // SAFETY: `chunk` is a writable buffer of exactly `available` bytes that outlives the
        // call, and `read` lives on this frame.
        unsafe {
            WinHttpReadData(
                handle.as_raw(),
                chunk.as_mut_ptr().cast(),
                available,
                &raw mut read,
            )
        }
        .map_err(|error| NetError::win32(Step::ReadBody, &error))?;
        if read == 0 {
            return Ok(body.into_bytes());
        }
        body.commit(usize::try_from(read).unwrap_or(0));
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::Networking::WinHttp::WinHttpQueryOption;

    use super::*;

    #[test]
    fn the_token_never_follows_a_redirect_to_another_server() {
        let session = WinHttpSession::open("test", Duration::from_secs(1)).unwrap();
        let mut policy = u32::MAX;
        let mut length = U32_BYTES;
        // SAFETY: the session is open and the option writes one u32, whose size is in `length`.
        unsafe {
            WinHttpQueryOption(
                session.handle.as_raw(),
                WINHTTP_OPTION_REDIRECT_POLICY,
                Some((&raw mut policy).cast()),
                &raw mut length,
            )
        }
        .unwrap();
        assert_eq!(policy, WINHTTP_OPTION_REDIRECT_POLICY_NEVER);
    }

    #[test]
    fn header_values_stop_at_the_reported_length() {
        let buffer: Vec<u16> = "4999\0".encode_utf16().collect();
        assert_eq!(decode_header_value(&buffer, 8), "4999");
    }

    #[test]
    fn a_reported_length_past_the_buffer_is_clamped() {
        let buffer: Vec<u16> = "60".encode_utf16().collect();
        assert_eq!(decode_header_value(&buffer, 400), "60");
    }
}
