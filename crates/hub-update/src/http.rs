//! One GET at a time. Windows does the work, so there is no TLS library to keep current and the
//! proxy of the system counts.

use std::fmt;

/// The server answered with something else than the file.
#[derive(Debug, PartialEq, Eq)]
pub struct Refused {
    pub status: u32,
    /// Seconds that the server asks to wait.
    pub retry_after: Option<u64>,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the server answered {}", self.status)
    }
}

impl std::error::Error for Refused {}

#[cfg(windows)]
pub use windows::get;

#[cfg(not(windows))]
pub fn get(_: &str, _: u64, _: impl FnMut(&[u8]) -> anyhow::Result<()>) -> anyhow::Result<()> {
    anyhow::bail!("there are no updates for this system yet")
}

#[cfg(windows)]
mod windows {
    use std::ffi::c_void;
    use std::io::Error;
    use std::ptr::{null, null_mut};

    use anyhow::{Context, Result, ensure};
    use hub_core::branding::APP_NAME;
    use widestring::{U16CString, u16cstr};
    use windows_sys::Win32::Networking::WinHttp::*;

    use super::Refused;

    struct Handle(*mut c_void);

    impl Handle {
        fn new(handle: *mut c_void) -> Result<Self> {
            if handle.is_null() { Err(failure()) } else { Ok(Self(handle)) }
        }
    }

    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: the handle is open and closed only here.
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }

    fn failure() -> anyhow::Error {
        let error = Error::last_os_error();
        // Windows has no text for the errors of WinHTTP outside its library.
        anyhow::anyhow!("no connection (code {})", error.raw_os_error().unwrap_or_default())
    }

    fn check(result: i32) -> Result<()> {
        if result == 0 { Err(failure()) } else { Ok(()) }
    }

    struct Address<'a> {
        secure: bool,
        host: &'a str,
        port: u16,
        path: &'a str,
    }

    fn split(url: &str) -> Option<Address<'_>> {
        let (scheme, rest) = url.split_once("://")?;
        let secure = scheme == "https";
        let (host, path) = rest.split_at(rest.find('/')?);
        let (host, port) = match host.split_once(':') {
            Some((host, port)) => (host, port.parse().ok()?),
            None => (host, if secure { 443 } else { 80 }),
        };
        Some(Address { secure, host, port, path })
    }

    /// Gives the file to `take` in parts. Fails when it has more than `limit` bytes.
    pub fn get(url: &str, limit: u64, mut take: impl FnMut(&[u8]) -> Result<()>) -> Result<()> {
        let address = split(url).context("a wrong address")?;
        let [name, host, path] = [APP_NAME, address.host, address.path].map(U16CString::from_str);
        let (name, host, path) = (name?, host?, path?);
        // SAFETY: the strings end in zero and outlive the calls. Each handle is checked, and the
        // locals are dropped in reverse, so a request never outlives its session.
        unsafe {
            let session = Handle::new(WinHttpOpen(
                name.as_ptr(),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                null(),
                null(),
                0,
            ))?;
            check(WinHttpSetTimeouts(session.0, 10_000, 10_000, 30_000, 30_000))?;
            let server = Handle::new(WinHttpConnect(session.0, host.as_ptr(), address.port, 0))?;
            let request = Handle::new(WinHttpOpenRequest(
                server.0,
                u16cstr!("GET").as_ptr(),
                path.as_ptr(),
                null(),
                null(),
                null(),
                // Then WinHTTP refuses to be sent on to an address without TLS.
                if address.secure { WINHTTP_FLAG_SECURE } else { 0 },
            ))?;
            // Windows would otherwise offer the user's sign-in to a proxy that asks for it.
            let off = WINHTTP_DISABLE_AUTHENTICATION | WINHTTP_DISABLE_COOKIES;
            check(WinHttpSetOption(
                request.0,
                WINHTTP_OPTION_DISABLE_FEATURE,
                (&raw const off).cast(),
                size_of_val(&off) as u32,
            ))?;
            check(WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0))?;
            check(WinHttpReceiveResponse(request.0, null_mut()))?;
            let status = number(&request, WINHTTP_QUERY_STATUS_CODE).context("no status")?;
            if status != 200 {
                let retry_after = number(&request, WINHTTP_QUERY_RETRY_AFTER);
                return Err(Refused { status: status as u32, retry_after }.into());
            }
            let mut buffer = vec![0u8; 16 << 10];
            let mut total = 0;
            loop {
                let mut count = 0;
                let size = buffer.len() as u32;
                check(WinHttpReadData(request.0, buffer.as_mut_ptr().cast(), size, &mut count))?;
                if count == 0 {
                    return Ok(());
                }
                total += u64::from(count);
                ensure!(total <= limit, "the file is larger than it should be");
                take(&buffer[..count as usize])?;
            }
        }
    }

    /// A header with a number. `None` when it is missing or has something else, such as a date.
    fn number(request: &Handle, header: u32) -> Option<u64> {
        let mut text = [0u16; 32];
        let mut size = size_of_val(&text) as u32;
        // SAFETY: `size` is the size of `text` in bytes. The name and the index are optional.
        let found = unsafe {
            WinHttpQueryHeaders(
                request.0,
                header,
                null(),
                text.as_mut_ptr().cast(),
                &mut size,
                null_mut(),
            )
        };
        if found == 0 {
            return None;
        }
        String::from_utf16_lossy(&text[..size as usize / 2]).trim().parse().ok()
    }

    #[cfg(test)]
    mod tests {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::thread;

        use super::*;

        /// Answers one request on this computer and gives back what was asked.
        fn serve(answer: &'static str) -> (String, thread::JoinHandle<String>) {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}/file", listener.local_addr().unwrap());
            let server = thread::spawn(move || {
                let mut stream = listener.accept().unwrap().0;
                let mut asked = Vec::new();
                while !asked.ends_with(b"\r\n\r\n") {
                    let mut byte = [0];
                    stream.read_exact(&mut byte).unwrap();
                    asked.push(byte[0]);
                }
                stream.write_all(answer.as_bytes()).unwrap();
                String::from_utf8(asked).unwrap()
            });
            (url, server)
        }

        fn fetch(answer: &'static str, limit: u64) -> (Result<Vec<u8>>, String) {
            let (url, server) = serve(answer);
            let mut body = Vec::new();
            let result = get(&url, limit, |part| {
                body.extend_from_slice(part);
                Ok(())
            });
            (result.map(|()| body), server.join().unwrap())
        }

        #[test]
        fn asks_without_saying_who_asks() {
            let (body, asked) = fetch("HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nabc", 3);
            assert_eq!(body.unwrap(), b"abc");
            let mut headers: Vec<_> =
                asked.lines().skip(1).filter_map(|l| l.split_once(": ")).collect();
            headers.retain(|(name, _)| *name != "Host" && *name != "Connection");
            assert_eq!(headers, [("User-Agent", APP_NAME)], "{asked}");
        }

        #[test]
        fn refuses_large_files_and_reports_interrupted_ones() {
            let answer = "HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nabcd";
            assert!(fetch(answer, 3).0.unwrap_err().to_string().contains("larger"));
            let cut = "HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nabcd";
            let (body, _) = fetch(cut, 9);
            assert!(body.is_err() || body.unwrap().len() < 9);
        }

        #[test]
        fn tells_a_limit_from_no_connection() {
            let answer = "HTTP/1.1 429 No\r\nRetry-After: 7200\r\nContent-Length: 0\r\n\r\n";
            let error = fetch(answer, 9).0.unwrap_err();
            let refused = error.downcast_ref::<Refused>();
            assert_eq!(refused, Some(&Refused { status: 429, retry_after: Some(7200) }));
            // Port 1 has no server.
            let error = get("http://127.0.0.1:1/", 9, |_| Ok(())).unwrap_err();
            assert!(error.downcast_ref::<Refused>().is_none());
        }

        #[test]
        fn splits_addresses() {
            let a = split("https://github.com/a/b").unwrap();
            assert_eq!((a.secure, a.host, a.port, a.path), (true, "github.com", 443, "/a/b"));
            let a = split("http://127.0.0.1:81/").unwrap();
            assert_eq!((a.secure, a.host, a.port, a.path), (false, "127.0.0.1", 81, "/"));
            assert!(split("github.com").is_none());
        }
    }
}
