//! HTTPS with Windows trust settings. No GitHub or device credentials.
use super::Result;
use std::{
    ffi::c_void,
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::Win32::Networking::WinHttp::*;

struct Handle(*mut c_void);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}
fn fail() -> String {
    format!(
        "Falha de conexão com o GitHub. Confira a internet e o proxy. {}",
        std::io::Error::last_os_error()
    )
}
fn handle(p: *mut c_void) -> Result<Handle> {
    if p.is_null() {
        Err(fail())
    } else {
        Ok(Handle(p))
    }
}
fn ok(n: i32) -> Result<()> {
    if n == 0 {
        Err(fail())
    } else {
        Ok(())
    }
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}
fn split(url: &str) -> Result<(&str, String)> {
    let invalid = "Destino de download não autorizado.";
    let (host, path) = url
        .strip_prefix("https://")
        .and_then(|s| s.split_once('/'))
        .ok_or(invalid)?;
    if !matches!(
        host,
        "api.github.com"
            | "github.com"
            | "release-assets.githubusercontent.com"
            | "objects.githubusercontent.com"
    ) || path.bytes().any(|b| b <= 32 || b == 92 || b >= 127)
    {
        return Err(invalid.into());
    }
    Ok((host, format!("/{path}")))
}

pub(super) fn get(
    mut url: String,
    max: u64,
    mut consume: impl FnMut(&[u8]) -> Result<()>,
) -> Result<()> {
    let start = Instant::now();
    // Synchronous handles are owned only by the worker thread and closed in reverse order.
    unsafe {
        let session = handle(WinHttpOpen(
            wide("DispositivosEthernet-Updater/1").as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        ))?;
        ok(WinHttpSetTimeouts(session.0, 8000, 10000, 15000, 30000))?;
        for _ in 0..4 {
            let (host, path) = split(&url)?;
            let server = handle(WinHttpConnect(session.0, wide(host).as_ptr(), 443, 0))?;
            let req = handle(WinHttpOpenRequest(
                server.0,
                null(),
                wide(&path).as_ptr(),
                null(),
                null(),
                null(),
                WINHTTP_FLAG_SECURE | WINHTTP_FLAG_ESCAPE_DISABLE,
            ))?;
            let flags = WINHTTP_DISABLE_REDIRECTS
                | WINHTTP_DISABLE_COOKIES
                | WINHTTP_DISABLE_AUTHENTICATION;
            ok(WinHttpSetOption(
                req.0,
                WINHTTP_OPTION_DISABLE_FEATURE,
                (&flags as *const u32).cast(),
                4,
            ))?;
            ok(WinHttpSendRequest(req.0, null(), 0, null(), 0, 0, 0))?;
            ok(WinHttpReceiveResponse(req.0, null_mut()))?;
            let mut status = 0u32;
            let mut len = 4;
            ok(WinHttpQueryHeaders(
                req.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                (&mut status as *mut u32).cast(),
                &mut len,
                null_mut(),
            ))?;
            match status {
                301 | 302 | 303 | 307 | 308 => {
                    let mut buf = vec![0u16; 16384];
                    len = (buf.len() * 2) as u32;
                    ok(WinHttpQueryHeaders(
                        req.0,
                        WINHTTP_QUERY_LOCATION,
                        null(),
                        buf.as_mut_ptr().cast(),
                        &mut len,
                        null_mut(),
                    ))?;
                    url = String::from_utf16(&buf[..len as usize / 2])
                        .map_err(|_| "Redirecionamento inválido.")?;
                    continue;
                }
                200 => {}
                403 | 429 => return Err(
                    "GitHub recusou a consulta ou limitou o acesso. Tente novamente mais tarde."
                        .into(),
                ),
                _ => {
                    return Err(format!(
                        "GitHub indisponível (HTTP {status}). Tente novamente mais tarde."
                    ))
                }
            }
            let mut buf = vec![0u8; 65536];
            let mut size = 0u64;
            loop {
                if start.elapsed() > Duration::from_secs(900) {
                    return Err("Tempo de download esgotado.".into());
                }
                let mut n = 0;
                ok(WinHttpReadData(
                    req.0,
                    buf.as_mut_ptr().cast(),
                    buf.len() as u32,
                    &mut n,
                ))?;
                if n == 0 {
                    return Ok(());
                }
                size += n as u64;
                if size > max {
                    return Err("Download maior que o permitido.".into());
                }
                consume(&buf[..n as usize])?;
            }
        }
    }
    Err("Redirecionamentos em excesso.".into())
}
pub(super) fn bytes(url: String, max: u64) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    get(url, max, |b| {
        data.extend_from_slice(b);
        Ok(())
    })?;
    Ok(data)
}
#[test]
fn redirects() {
    for u in [
        "http://github.com/x",
        "https://github.com.evil.org/x",
        "https://github.com@other.com/x",
        "https://github.com/x\n",
    ] {
        assert!(split(u).is_err());
    }
    assert!(split("https://release-assets.githubusercontent.com/a?sig=Z%20Y").is_ok());
}
