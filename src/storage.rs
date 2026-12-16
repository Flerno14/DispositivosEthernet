use std::{fs, io, os::windows::fs::OpenOptionsExt, path::Path, thread, time::Duration};

// Keep the lock on a separate file because the JSON is replaced at commit.
pub(super) fn update<T: Default + serde::de::DeserializeOwned + serde::Serialize>(
    path: &Path,
    edit: impl FnOnce(&mut T),
) -> io::Result<T> {
    fs::create_dir_all(path.parent().unwrap())?;
    let mut attempts = 0;
    let _lock = loop {
        match fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .share_mode(0)
            .open(path.with_extension("lock"))
        {
            Ok(f) => break f,
            Err(e) if e.raw_os_error() == Some(32) && attempts < 25 => {
                attempts += 1;
                thread::sleep(Duration::from_millis(8));
            }
            Err(e) => return Err(e),
        }
    };
    let mut current = match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => T::default(),
        Err(e) => return Err(e),
    };
    edit(&mut current);
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&tmp, serde_json::to_vec(&current)?)?;
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(tmp);
        return Err(e);
    }
    Ok(current)
}
