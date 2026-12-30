use std::ffi::c_void;
use std::fs;
use std::io::{Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::path::PathBuf;

const ENGINE: &[u8] = include_bytes!("../Rede.dll");

const SDK: &[u8] = include_bytes!(env!("NETSDK_FILE"));

fn library(name: &str, bytes: &'static [u8]) -> std::io::Result<(PathBuf, fs::File)> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hash = DefaultHasher::new();
    bytes.hash(&mut hash);
    let base = std::env::var_os("LOCALAPPDATA").ok_or(std::io::ErrorKind::NotFound)?;
    let dir = PathBuf::from(base)
        .join("DispositivosEthernet")
        .join(format!("{:016x}", hash.finish()));
    fs::create_dir_all(&dir)?;
    let path = dir.join(name);
    if !path.exists() {
        let temp = dir.join(format!("{}.tmp", std::process::id()));
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        let result = (|| {
            file.write_all(bytes)?;
            file.sync_all()?;
            drop(file);
            match fs::rename(&temp, &path) {
                Err(_) if path.exists() => Ok(()),
                other => other,
            }
        })();
        let _ = fs::remove_file(&temp);
        result?;
    }
    // Allow concurrent readers but keep the verified file locked through CLR execution.
    let mut file = fs::OpenOptions::new()
        .read(true)
        .share_mode(1) // FILE_SHARE_READ
        .open(&path)?;
    if file.metadata()?.len() != bytes.len() as u64 {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    let mut buffer = vec![0u8; 128 * 1024];
    for chunk in bytes.chunks(buffer.len()) {
        file.read_exact(&mut buffer[..chunk.len()])?;
        if &buffer[..chunk.len()] != chunk {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
    }
    Ok((path, file))
}

#[repr(C, align(4))]
struct Guid([u8; 16]);
#[cfg_attr(
    target_arch = "x86",
    link(name = "mscoree", kind = "raw-dylib", import_name_type = "undecorated")
)]
#[cfg_attr(not(target_arch = "x86"), link(name = "mscoree", kind = "raw-dylib"))]
extern "system" {
    fn CorBindToRuntimeEx(
        version: *const u16,
        flavor: *const u16,
        flags: u32,
        class: *const Guid,
        iid: *const Guid,
        host: *mut *mut c_void,
    ) -> i32;
}
pub fn run() -> Result<(), String> {
    let (path, _verified_engine) = library("Rede.dll", ENGINE).map_err(|e| e.to_string())?;
    let sdk = if std::env::args_os().nth(2).as_deref() == Some(std::ffi::OsStr::new("--sdk")) {
        Some(
            library("dhnetsdk.dll", SDK)
                .map_err(|e| format!("Falha ao preparar o SDK incorporado: {e}"))?,
        )
    } else {
        None
    };
    let sdk_path: Vec<u16> = sdk
        .as_ref()
        .map(|(p, _)| {
            p.parent()
                .unwrap()
                .as_os_str()
                .encode_wide()
                .chain(Some(0))
                .collect()
        })
        .unwrap_or_else(|| vec![0]);
    let path: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }
    let cls = Guid([
        0x6e, 0xa0, 0xf1, 0x90, 0x12, 0x77, 0x62, 0x47, 0x86, 0xb5, 0x7a, 0x5e, 0xba, 0x6b, 0xdb,
        0x02,
    ]);
    let iid = Guid([
        0x6c, 0xa0, 0xf1, 0x90, 0x12, 0x77, 0x62, 0x47, 0x86, 0xb5, 0x7a, 0x5e, 0xba, 0x6b, 0xdb,
        0x02,
    ]);
    let mut host = std::ptr::null_mut();
    fn check(hr: i32) -> Result<(), String> {
        if hr < 0 {
            Err(format!("Inicialização do .NET Framework: 0x{hr:08X}"))
        } else {
            Ok(())
        }
    }
    // ICLRRuntimeHost from mscoree.h: IUnknown precedes Start and ExecuteInDefaultAppDomain.
    unsafe {
        check(CorBindToRuntimeEx(
            wide("v4.0.30319").as_ptr(),
            std::ptr::null(),
            0,
            &cls,
            &iid,
            &mut host,
        ))?;
        let table = *(host as *const *const *const c_void);
        let start: unsafe extern "system" fn(*mut c_void) -> i32 =
            std::mem::transmute(*table.add(3));
        let execute: unsafe extern "system" fn(
            *mut c_void,
            *const u16,
            *const u16,
            *const u16,
            *const u16,
            *mut u32,
        ) -> i32 = std::mem::transmute(*table.add(11));
        let release: unsafe extern "system" fn(*mut c_void) -> u32 =
            std::mem::transmute(*table.add(2));
        let result = check(start(host)).and_then(|_| {
            let mut code = 0;
            check(execute(
                host,
                path.as_ptr(),
                wide("Engine").as_ptr(),
                wide("Run").as_ptr(),
                sdk_path.as_ptr(),
                &mut code,
            ))
        });
        release(host);
        result
    }
}
