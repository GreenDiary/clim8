use std::ffi::c_void;
use windows::core::{w, PCWSTR};
use windows::Win32::Networking::WinHttp::{
    WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
    WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_ADDREQ_FLAG_REPLACE, WINHTTP_FLAG_SECURE,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};

const DEFAULT_MAX_BYTES: usize = 10 * 1024 * 1024;
const USER_AGENT: &str = concat!(
    "Clim8/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/GreenDiary/clim8)"
);

struct WinHttpGuard(*mut c_void);

impl Drop for WinHttpGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Performs an HTTPS GET request using Windows' native WinHTTP stack (zero OpenSSL bloat).
pub fn get_bytes(url: &str, headers: &[(&str, &str)]) -> Result<Vec<u8>, String> {
    request_bytes("GET", url, headers, None, DEFAULT_MAX_BYTES, 18_000)
}

/// Performs an HTTPS GET request with custom size cap and receive timeout (used for release downloads).
pub fn get_bytes_with_limit(
    url: &str,
    headers: &[(&str, &str)],
    max_bytes: usize,
    receive_timeout_ms: i32,
) -> Result<Vec<u8>, String> {
    request_bytes("GET", url, headers, None, max_bytes, receive_timeout_ms)
}

/// Performs an HTTPS POST request with a JSON body using Windows' native WinHTTP stack.
pub fn post_json(url: &str, headers: &[(&str, &str)], body: &[u8]) -> Result<Vec<u8>, String> {
    let mut all_headers = Vec::with_capacity(headers.len() + 1);
    all_headers.push(("Content-Type", "application/json"));
    all_headers.extend_from_slice(headers);
    request_bytes("POST", url, &all_headers, Some(body), DEFAULT_MAX_BYTES, 12_000)
}

fn request_bytes(
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
    max_bytes: usize,
    receive_timeout_ms: i32,
) -> Result<Vec<u8>, String> {
    let rest = url
        .strip_prefix("https://")
        .ok_or_else(|| format!("Only HTTPS URLs are supported: {url}"))?;
    let (host_port, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) => {
            (h, p.parse::<u16>().unwrap_or(443))
        }
        _ => (host_port, 443),
    };

    unsafe {
        let ua_w = to_wide(USER_AGENT);
        let session = WinHttpOpen(
            PCWSTR(ua_w.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if session.is_null() {
            return Err("WinHttpOpen failed".into());
        }
        let _session_guard = WinHttpGuard(session);
        let _ = WinHttpSetTimeouts(session, 8_000, 8_000, 12_000, receive_timeout_ms);

        let host_w = to_wide(host);
        let connect = WinHttpConnect(session, PCWSTR(host_w.as_ptr()), port, 0);
        if connect.is_null() {
            return Err(format!("WinHttpConnect failed for {host}"));
        }
        let _connect_guard = WinHttpGuard(connect);

        let method_w = if method == "POST" {
            w!("POST")
        } else {
            w!("GET")
        };
        let path_w = to_wide(path);
        let request = WinHttpOpenRequest(
            connect,
            method_w,
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        );
        if request.is_null() {
            return Err("WinHttpOpenRequest failed".into());
        }
        let _request_guard = WinHttpGuard(request);

        for (k, v) in headers {
            let line = format!("{k}: {v}\r\n");
            let line_w: Vec<u16> = line.encode_utf16().collect();
            let _ = WinHttpAddRequestHeaders(
                request,
                &line_w,
                WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
            );
        }

        let (opt_ptr, opt_len) = match body {
            Some(b) if !b.is_empty() => (Some(b.as_ptr() as *const c_void), b.len() as u32),
            _ => (None, 0),
        };
        WinHttpSendRequest(request, None, opt_ptr, opt_len, opt_len, 0)
            .map_err(|e| format!("WinHttpSendRequest failed: {e}"))?;
        WinHttpReceiveResponse(request, std::ptr::null_mut())
            .map_err(|e| format!("WinHttpReceiveResponse failed: {e}"))?;

        let mut status: u32 = 0;
        let mut status_len: u32 = std::mem::size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status as *mut u32 as *mut c_void),
            &mut status_len,
            std::ptr::null_mut(),
        )
        .map_err(|e| format!("WinHttpQueryHeaders failed: {e}"))?;

        if !(200..300).contains(&status) {
            return Err(format!("HTTP {status} for {url}"));
        }

        let mut out = Vec::new();
        loop {
            let mut available: u32 = 0;
            WinHttpQueryDataAvailable(request, &mut available)
                .map_err(|e| format!("WinHttpQueryDataAvailable failed: {e}"))?;
            if available == 0 {
                break;
            }
            let next_len = out.len().saturating_add(available as usize);
            if next_len > max_bytes {
                return Err(format!("Response exceeded size limit ({max_bytes} bytes)"));
            }
            let start = out.len();
            out.resize(next_len, 0);
            let mut read: u32 = 0;
            WinHttpReadData(
                request,
                out[start..].as_mut_ptr() as *mut c_void,
                available,
                &mut read,
            )
            .map_err(|e| format!("WinHttpReadData failed: {e}"))?;
            out.truncate(start + read as usize);
            if read == 0 {
                break;
            }
        }

        Ok(out)
    }
}
