//! Anonymous, read-only access to Fishcreen's latest public release.
use std::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use windows_sys::{core::w, Win32::Networking::WinHttp::*};

const NETWORK_ERROR: &str = "无法连接 GitHub，请检查网络后重试";
const MAX_BYTES: usize = 256 * 1024;

struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void) -> Result<Self, &'static str> {
        if raw.is_null() {
            Err(NETWORK_ERROR)
        } else {
            Ok(Self(raw))
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

// Synchronous WinHTTP runs on a background worker. The handles are dropped
// in reverse order, and no pointer outlives its buffer or the request.
pub fn latest_release() -> Result<Vec<u8>, &'static str> {
    unsafe {
        let session = Handle::new(WinHttpOpen(
            w!("fishcreen"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        ))?;
        if WinHttpSetTimeouts(session.0, 4000, 5000, 5000, 8000) == 0 {
            return Err(NETWORK_ERROR);
        }
        let connection = Handle::new(WinHttpConnect(session.0, w!("api.github.com"), 443, 0))?;
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            w!("GET"),
            w!("/repos/tori-RR/fishcreen/releases/latest"),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE | WINHTTP_FLAG_REFRESH,
        ))?;
        let disable =
            WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION;
        if WinHttpSetOption(
            request.0,
            WINHTTP_OPTION_DISABLE_FEATURE,
            (&disable as *const u32).cast(),
            size_of::<u32>() as u32,
        ) == 0
            || WinHttpSendRequest(
                request.0,
                w!("Accept: application/vnd.github+json\r\n"),
                u32::MAX,
                null(),
                0,
                0,
                0,
            ) == 0
            || WinHttpReceiveResponse(request.0, null_mut()) == 0
        {
            return Err(NETWORK_ERROR);
        }
        let mut status = 0u32;
        let mut size = size_of::<u32>() as u32;
        if WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&mut status as *mut u32).cast(),
            &mut size,
            null_mut(),
        ) == 0
        {
            return Err(NETWORK_ERROR);
        }
        match status {
            200 => {}
            403 | 429 => return Err("GitHub 限制了请求，请稍后重试"),
            404 => return Err("未找到公开的正式版"),
            _ => return Err("GitHub 暂时无法提供版本信息，请稍后重试"),
        }

        let mut body = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            let mut read = 0;
            if WinHttpReadData(
                request.0,
                chunk.as_mut_ptr().cast(),
                chunk.len() as u32,
                &mut read,
            ) == 0
            {
                return Err(NETWORK_ERROR);
            }
            if read == 0 {
                return Ok(body);
            }
            if body.len() + read as usize > MAX_BYTES {
                return Err("GitHub 返回的版本信息过大");
            }
            body.extend_from_slice(&chunk[..read as usize]);
        }
    }
}
