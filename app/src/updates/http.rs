//! Synchronous WinHTTP is confined to a worker. Windows performs TLS checks.
//! Never forward cookies, credentials or redirects to an arbitrary host.
use super::{Cancel, FEED, Result};
use std::{
    ffi::c_void,
    ptr::{null, null_mut},
    sync::atomic::Ordering,
    time::{Duration, Instant},
};
use windows::{
    Win32::Networking::WinHttp::*,
    core::{Error, HSTRING, PCWSTR, w},
};

struct Handle(*mut c_void);
impl Handle {
    fn new(raw: *mut c_void) -> windows::core::Result<Self> {
        if raw.is_null() {
            Err(Error::from_thread())
        } else {
            Ok(Self(raw))
        }
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

fn endpoint(url: &str, redirect: bool) -> Result<(&str, &str)> {
    let (host, path) = url
        .strip_prefix("https://")
        .and_then(|s| s.split_once('/'))
        .ok_or("仅支持 HTTPS 更新地址。")?;
    let allowed = if redirect {
        matches!(
            host,
            "release-assets.githubusercontent.com" | "objects.githubusercontent.com"
        )
    } else {
        url == FEED || host == "github.com"
    };
    if !allowed
        || path.is_empty()
        || path.contains(['\\', '#'])
        || !path.bytes().all(|b| b.is_ascii_graphic())
    {
        return Err("拒绝不受信任的更新地址。".into());
    }
    Ok((host, path))
}

pub(super) fn get(
    url: &str,
    max: u64,
    cancel: &Cancel,
    write: impl FnMut(&[u8]) -> Result<()>,
) -> Result<u64> {
    let (host, path) = endpoint(url, false)?;
    transfer(host, path, 443, true, max, cancel, write)
}

fn transfer(
    host: &str,
    path: &str,
    port: u16,
    secure: bool,
    max: u64,
    cancel: &Cancel,
    mut write: impl FnMut(&[u8]) -> Result<()>,
) -> Result<u64> {
    let deadline = Instant::now() + Duration::from_secs(if max <= super::LIMIT { 35 } else { 600 });
    let check = || -> Result<()> {
        if cancel.load(Ordering::Relaxed) {
            return Err("已取消更新。".into());
        }
        if Instant::now() >= deadline {
            return Err("下载超时。".into());
        }
        Ok(())
    };
    let mut address = (host.to_owned(), path.to_owned());
    check()?;
    // All handles and UTF-16 argument buffers outlive their synchronous calls.
    unsafe {
        let proxy = if secure {
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY
        } else {
            WINHTTP_ACCESS_TYPE_NO_PROXY
        };
        let session = Handle::new(WinHttpOpen(
            w!("ValorantToxicTamer-Rust/1"),
            proxy,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ))?;
        WinHttpSetTimeouts(session.0, 5000, 7000, 7000, 12000)?;
        let mut retries = 0;
        let mut redirects = 0;
        loop {
            check()?;
            let conn = Handle::new(WinHttpConnect(
                session.0,
                &HSTRING::from(&address.0),
                port,
                0,
            ))?;
            let flags = if secure {
                WINHTTP_FLAG_SECURE | WINHTTP_FLAG_REFRESH
            } else {
                WINHTTP_FLAG_REFRESH
            };
            let request = Handle::new(WinHttpOpenRequest(
                conn.0,
                w!("GET"),
                &HSTRING::from(format!("/{}", address.1)),
                PCWSTR::null(),
                PCWSTR::null(),
                null(),
                flags,
            ))?;
            let h = request.0;
            WinHttpSetOption(
                Some(h),
                WINHTTP_OPTION_REDIRECT_POLICY,
                Some(&WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_ne_bytes()),
            )?;
            WinHttpSetOption(
                Some(h),
                WINHTTP_OPTION_DISABLE_FEATURE,
                Some(&(WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION).to_ne_bytes()),
            )?;
            let response = WinHttpSendRequest(h, None, None, 0, 0, 0)
                .and_then(|_| WinHttpReceiveResponse(h, null_mut()));
            if let Err(e) = response {
                if retries == 0
                    && matches!(
                        e.code().0 as u32 & 0xffff,
                        12002 | 12007 | 12029 | 12030 | 12031
                    )
                {
                    retries += 1;
                    std::thread::sleep(Duration::from_millis(400));
                    continue;
                }
                return Err(format!("无法连接更新服务。{e}").into());
            }
            check()?;
            let mut status = 0u32;
            let mut len = 4;
            WinHttpQueryHeaders(
                h,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some((&raw mut status).cast()),
                &mut len,
                null_mut(),
            )?;
            match status {
                200 => {}
                301 | 302 | 303 | 307 | 308 if secure && host == "github.com" && redirects < 3 => {
                    let mut buffer = vec![0u16; 8192];
                    len = (buffer.len() * 2) as u32;
                    WinHttpQueryHeaders(
                        h,
                        WINHTTP_QUERY_LOCATION,
                        PCWSTR::null(),
                        Some(buffer.as_mut_ptr().cast()),
                        &mut len,
                        null_mut(),
                    )?;
                    let location = String::from_utf16(&buffer[..len as usize / 2])?;
                    let (next, path) = endpoint(&location, true)?;
                    address = (next.to_owned(), path.to_owned());
                    redirects += 1;
                    continue;
                }
                404 if max == super::LIMIT => {
                    return Err("Rust 更新清单尚未发布或暂时不可用（HTTP 404）。".into());
                }
                _ => return Err(format!("更新服务器返回 HTTP {status}。").into()),
            }
            let mut size = 0;
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                check()?;
                let mut count = 0u32;
                WinHttpReadData(h, buf.as_mut_ptr().cast(), buf.len() as u32, &mut count)?;
                check()?;
                if count == 0 {
                    return Ok(size);
                }
                size += u64::from(count);
                if size > max {
                    return Err("下载内容超过预期大小。".into());
                }
                write(&buf[..count as usize])?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn redirect_hosts_and_scheme() {
        assert!(endpoint("https://release-assets.githubusercontent.com/a?sig=a", true).is_ok());
        for url in [
            "http://objects.githubusercontent.com/a",
            "https://github.com/a",
            "https://objects.githubusercontent.com.evil/a",
            "https://objects.githubusercontent.com@localhost/a",
            "https://objects.githubusercontent.com/a\n",
        ] {
            assert!(endpoint(url, true).is_err())
        }
    }
    #[test]
    fn local_http_limits_and_cancellation() {
        use std::{
            io::{Read, Write},
            net::TcpListener,
        };
        for (status, limit, success) in [
            (200, 4, true),
            (200, 3, false),
            (403, 4, false),
            (302, 4, false),
        ] {
            let server = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = server.local_addr().unwrap().port();
            let worker = std::thread::spawn(move || {
                let (mut sock, _) = server.accept().unwrap();
                let mut request = [0; 2048];
                let _ = sock.read(&mut request);
                write!(
                    sock,
                    "HTTP/1.1 {status} mock\r\nConnection: close\r\nContent-Length: 4\r\n\r\nMZok"
                )
                .unwrap();
            });
            let mut output = vec![];
            let result = transfer(
                "127.0.0.1",
                "test",
                port,
                false,
                limit,
                &Cancel::new(false),
                |data| {
                    output.extend_from_slice(data);
                    Ok(())
                },
            );
            worker.join().unwrap();
            assert_eq!(result.is_ok(), success, "{result:?}");
            if success {
                assert_eq!(output, b"MZok")
            } else {
                assert!(output.is_empty())
            }
        }
        assert!(get(FEED, 1024, &Cancel::new(true), |_| panic!()).is_err());
    }
}
