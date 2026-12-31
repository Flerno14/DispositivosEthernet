pub(super) mod backups;
use super::{
    catalog::{Binary, Offer, ARCH, CURRENT},
    http, Result,
};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, Read, Seek, SeekFrom, Write},
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::Storage::FileSystem::{
    MoveFileW, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_DELETE_ON_CLOSE, FILE_SHARE_READ,
};

#[derive(Default, Clone)]
pub(super) struct Progress {
    pub bytes: Arc<AtomicU64>,
    pub cancel: Arc<AtomicBool>,
}
pub(super) struct Download {
    pub path: PathBuf,
    pub offer: Offer,
}
impl Drop for Download {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}
fn disk(e: std::io::Error) -> String {
    format!("Não foi possível gravar a atualização. Confira a permissão da pasta e o espaço disponível. {e}")
}
fn unique() -> String {
    format!(
        "{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    )
}
fn check(file: &mut File, spec: &Binary) -> Result<()> {
    let bad = "Formato de executável ou arquitetura incompatível.";
    if file.metadata().map_err(disk)?.len() != spec.size {
        return Err("Tamanho diferente do manifesto assinado.".into());
    }
    file.rewind().map_err(disk)?;
    let mut hash = Sha256::new();
    std::io::copy(file, &mut hash).map_err(disk)?;
    if !format!("{:x}", hash.finalize()).eq_ignore_ascii_case(&spec.sha256) {
        return Err("SHA-256 diferente do manifesto assinado.".into());
    }
    file.rewind().map_err(disk)?;
    let mut dos = [0u8; 64];
    file.read_exact(&mut dos).map_err(|_| bad)?;
    let offset = u32::from_le_bytes(dos[60..].try_into().unwrap());
    file.seek(SeekFrom::Start(offset.into())).map_err(disk)?;
    let mut pe = [0; 6];
    file.read_exact(&mut pe).map_err(|_| bad)?;
    let cpu = u16::from_le_bytes([pe[4], pe[5]]);
    if &dos[..2] != b"MZ"
        || &pe[..4] != b"PE\0\0"
        || spec.arch != ARCH
        || cpu != if ARCH == "x64" { 0x8664 } else { 0x14c }
    {
        return Err(bad.into());
    }
    Ok(())
}
pub(super) fn download(offer: Offer, progress: Progress) -> Result<Download> {
    let path = std::env::current_exe()
        .map_err(disk)?
        .with_extension(format!("{}.part", unique()));
    let mut out = OpenOptions::new()
        .create_new(true)
        .read(true)
        .write(true)
        .share_mode(0)
        .open(&path)
        .map_err(disk)?;
    let d = Download { path, offer };
    let result = (|| {
        http::get(d.offer.url.clone(), d.offer.file.size, |bytes| {
            if progress.cancel.load(Ordering::Relaxed) {
                return Err("Download cancelado.".into());
            }
            out.write_all(bytes).map_err(disk)?;
            progress
                .bytes
                .fetch_add(bytes.len() as u64, Ordering::Relaxed);
            Ok(())
        })?;
        out.sync_all().map_err(disk)?;
        check(&mut out, &d.offer.file)
    })();
    drop(out);
    result?;
    Ok(d)
}
fn move_new(from: &Path, to: &Path) -> Result<()> {
    let wide = |p: &Path| {
        p.as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect::<Vec<_>>()
    };
    // MoveFileW never overwrites an existing file.
    if unsafe { MoveFileW(wide(from).as_ptr(), wide(to).as_ptr()) } == 0 {
        return Err(disk(std::io::Error::last_os_error()));
    }
    Ok(())
}
fn launch(path: &Path, version: &str) -> Result<()> {
    let mut cmd = Command::new(path);
    if std::env::args_os().any(|s| s == "--software") {
        cmd.arg("--software");
    }
    let mut child = cmd
        .arg("--apos-atualizar")
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("O Windows não abriu a nova versão. {e}"))?;
    let stdout = child.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let mut line = String::new();
        let _ = BufReader::new(stdout).take(128).read_line(&mut line);
        let _ = tx.send(line);
    });
    let deadline = Instant::now() + Duration::from_secs(75);
    while Instant::now() < deadline {
        if !matches!(child.try_wait(), Ok(None)) {
            break;
        }
        match rx.recv_timeout(Duration::from_millis(250)) {
            Ok(line) if line.trim() == format!("READY {version}") => {
                thread::sleep(Duration::from_millis(400));
                if matches!(child.try_wait(), Ok(None)) {
                    return Ok(());
                }
                break;
            }
            Ok(_) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            Err(_) => {}
        }
    }
    if matches!(child.try_wait(), Ok(None)) {
        let _ = child.kill();
        let _ = child.wait();
    }
    Err("A nova versão não confirmou a abertura da janela.".into())
}
fn verified(path: &Path, spec: &Binary) -> Result<File> {
    if fs::symlink_metadata(path).map_err(disk)?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT
        != 0
    {
        return Err("Caminho de atualização indireto.".into());
    }
    let mut f = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)
        .map_err(disk)?;
    check(&mut f, spec)?;
    Ok(f)
}
fn swap(exe: &Path, d: Download, launch: impl FnOnce(&Path, &str) -> Result<()>) -> Result<()> {
    let backup = exe.with_extension(format!("{CURRENT}-{}.bak", unique()));
    drop(verified(&d.path, &d.offer.file)?);
    move_new(exe, &backup)?;
    let mut moved = false;
    let result = (|| {
        move_new(&d.path, exe)?;
        moved = true;
        // Keep the verified image locked against writes and renames through process creation.
        let _hold = verified(exe, &d.offer.file)?;
        launch(exe, &d.offer.version)
    })();
    if let Err(e) = result {
        let restored = (!moved || move_new(exe, &d.path).is_ok()) && move_new(&backup, exe).is_ok();
        if !restored {
            return Err(format!(
                "{e} Restaure a cópia de segurança em {}",
                backup.display()
            ));
        }
        return Err(format!("{e} A versão anterior foi restaurada."));
    }
    Ok(())
}
pub(super) fn stamp() -> Option<(u64, u64, u64)> {
    let m = fs::symlink_metadata(std::env::current_exe().ok()?).ok()?;
    (m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0).then_some((
        m.creation_time(),
        m.last_write_time(),
        m.len(),
    ))
}
pub(super) fn apply(d: Download, original: Option<(u64, u64, u64)>) -> Result<()> {
    let exe = std::env::current_exe().map_err(disk)?;
    let _lock = lock(&exe)?;
    if original.is_none() || original != stamp() {
        return Err("Executável alterado desde a abertura. Reinicie o aplicativo.".into());
    }
    swap(&exe, d, launch)
}
fn lock(exe: &Path) -> Result<File> {
    OpenOptions::new()
        .create_new(true)
        .write(true)
        .share_mode(0)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
        .open(exe.with_extension("atualizando.lock"))
        .map_err(|_| {
            "Não foi possível reservar a pasta. Verifique se há outra atualização aberta."
                .to_owned()
        })
}
#[cfg(test)]
mod tests;
