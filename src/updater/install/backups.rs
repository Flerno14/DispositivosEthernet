use super::*;
use crate::updater::catalog;
use std::os::windows::io::AsRawHandle;
use windows_sys::Win32::{
    Foundation::GENERIC_READ,
    Storage::FileSystem::{
        FileDispositionInfo, SetFileInformationByHandle, DELETE, FILE_DISPOSITION_INFO,
        FILE_FLAG_OPEN_REPARSE_POINT,
    },
};

#[derive(Clone)]
pub(in crate::updater) struct CopyInfo {
    pub path: PathBuf,
    pub version: String,
    pub size: u64,
    pub time: u64,
    pub verification: Result<()>,
    pub notes: String,
}

#[derive(Default)]
pub(in crate::updater) struct Listing {
    pub items: Vec<CopyInfo>,
    pub removed: usize,
    pub errors: usize,
}

impl Listing {
    // The list is sorted newest first. Invalid files never consume a retention slot.
    pub fn cleanup_indices(&self, keep: u8) -> Vec<usize> {
        if !(1..=10).contains(&keep) {
            return Vec::new();
        }
        self.items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.verification.is_ok())
            .skip(keep as usize)
            .map(|(i, _)| i)
            .collect()
    }
}

fn identify(exe: &Path, path: &Path) -> Option<(String, u64)> {
    if exe.parent() != path.parent() {
        return None;
    }
    let name = path.file_name()?.to_str()?;
    let stem = exe.file_stem()?.to_str()?;
    let suffix = name
        .strip_prefix(stem)?
        .strip_prefix('.')?
        .strip_suffix(".bak")?;
    let (v, stamp) = suffix.split_once('-')?;
    catalog::version(v).ok()?;
    let (pid, t) = stamp.split_once('-')?;
    let id = pid.parse::<u32>().ok()?;
    let nanos = t.parse::<u64>().ok()?;
    if id == 0 || pid != id.to_string() || t.len() != 19 || t != nanos.to_string() {
        return None;
    }
    Some((v.into(), nanos))
}

fn open_checked(path: &Path, spec: &Binary, delete: bool) -> Result<File> {
    let mut file = OpenOptions::new()
        .read(true)
        .access_mode(if delete {
            GENERIC_READ | DELETE
        } else {
            GENERIC_READ
        })
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(|e| format!("Não foi possível acessar a cópia. {e}"))?;
    let meta = file.metadata().map_err(disk)?;
    if !meta.is_file() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err("Cópia indireta ou inválida.".into());
    }
    check(&mut file, spec)?;
    Ok(file)
}

fn remove_checked(path: &Path, spec: &Binary) -> Result<()> {
    let file = open_checked(path, spec, true)?;
    let disposition = FILE_DISPOSITION_INFO { DeleteFile: 1 };
    // Delete by the same exclusive-write handle used for verification.
    let ok = unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileDispositionInfo,
            (&disposition as *const FILE_DISPOSITION_INFO).cast(),
            std::mem::size_of_val(&disposition) as u32,
        )
    };
    if ok == 0 {
        return Err(disk(std::io::Error::last_os_error()));
    }
    Ok(())
}

fn scan(exe: &Path, offers: &[Offer], keep: u8) -> Result<Listing> {
    let mut list = Listing::default();
    let dir = exe.parent().ok_or("Pasta do aplicativo indisponível.")?;
    for entry in fs::read_dir(dir).map_err(disk)? {
        let path = entry.map_err(disk)?.path();
        let Some((version, time)) = identify(exe, &path) else {
            continue;
        };
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.is_file() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            continue;
        }
        let offer = offers.iter().find(|o| o.version == version);
        let verification = match catalog::version(&version)?.cmp(&catalog::version(CURRENT)?) {
            std::cmp::Ordering::Equal => Err("Mesma versão instalada.".into()),
            std::cmp::Ordering::Greater => Err("Versão posterior à instalada.".into()),
            std::cmp::Ordering::Less => match offer {
                None => Err("Versão sem manifesto no catálogo local.".into()),
                Some(o) => open_checked(&path, &o.file, false).map(|_| ()),
            },
        };
        let notes = offer
            .filter(|_| verification.is_ok())
            .map(|o| o.notes.clone())
            .unwrap_or_default();
        list.items.push(CopyInfo {
            path,
            version,
            time,
            size: meta.len(),
            verification,
            notes,
        });
    }
    list.items.sort_by_key(|item| std::cmp::Reverse(item.time));
    let plan = list.cleanup_indices(keep);
    if !plan.is_empty() {
        let mut index = 0;
        list.items.retain(|item| {
            let candidate = plan.binary_search(&index).is_ok();
            index += 1;
            if !candidate {
                return true;
            }
            let Some(o) = offers.iter().find(|o| o.version == item.version) else {
                return true;
            };
            if remove_checked(&item.path, &o.file).is_ok() {
                list.removed += 1;
                false
            } else {
                list.errors += 1;
                true
            }
        });
    }
    Ok(list)
}

pub(in crate::updater) fn list(keep: u8) -> Result<Listing> {
    let exe = std::env::current_exe().map_err(disk)?;
    let _guard = if keep > 0 { Some(lock(&exe)?) } else { None };
    scan(&exe, &catalog::archives()?, keep)
}

fn stage(exe: &Path, item: &CopyInfo, offer: Offer) -> Result<Download> {
    let (version, _) = identify(exe, &item.path).ok_or("Nome de backup inválido.")?;
    if item.verification.is_err()
        || version != item.version
        || version != offer.version
        || catalog::version(&version)? >= catalog::version(CURRENT)?
    {
        return Err("Versão incompatível para restauração.".into());
    }
    let mut source = open_checked(&item.path, &offer.file, false)?;
    source.rewind().map_err(disk)?;
    let path = exe.with_extension(format!("{}.part", unique()));
    let mut out = OpenOptions::new()
        .create_new(true)
        .read(true)
        .write(true)
        .share_mode(0)
        .open(&path)
        .map_err(disk)?;
    let d = Download { path, offer };
    let result = (|| {
        std::io::copy(&mut source, &mut out).map_err(disk)?;
        out.sync_all().map_err(disk)?;
        check(&mut out, &d.offer.file)
    })();
    drop(out);
    result?;
    Ok(d)
}

pub(in crate::updater) fn restore(item: CopyInfo, stamp: Option<(u64, u64, u64)>) -> Result<()> {
    let exe = std::env::current_exe().map_err(disk)?;
    let offer = catalog::archives()?
        .into_iter()
        .find(|o| o.version == item.version)
        .ok_or("Manifesto da cópia indisponível.")?;
    apply(stage(&exe, &item, offer)?, stamp)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder() -> PathBuf {
        let root = std::env::temp_dir().join(format!("de-versions-{}", unique()));
        fs::create_dir(&root).unwrap();
        root
    }

    fn fake_offer() -> (Offer, Vec<u8>) {
        let mut data = vec![0; 100];
        data[..2].copy_from_slice(b"MZ");
        data[60] = 64;
        data[64..66].copy_from_slice(b"PE");
        data[68..70].copy_from_slice(&if ARCH == "x64" { 0x8664u16 } else { 0x14c }.to_le_bytes());
        let offer = Offer {
            version: "6.34.0".into(),
            notes: String::new(),
            url: String::new(),
            file: Binary {
                arch: ARCH.into(),
                size: data.len() as u64,
                sha256: format!("{:x}", Sha256::digest(&data)),
            },
        };
        (offer, data)
    }

    #[test]
    fn signed_legacy_manifests() {
        let offers = catalog::archives().unwrap();
        for minor in 17..=39 {
            assert!(offers
                .iter()
                .any(|o| o.version == format!("6.{minor}.0") && o.file.arch == ARCH));
        }
    }
    #[test]
    fn retention_preserves_unrelated_and_damaged_files() {
        let root = folder();
        let exe = root.join("App.test.exe");
        let (offer, data) = fake_offer();
        let backups: Vec<_> = (0..4)
            .map(|n| root.join(format!("App.test.6.34.0-12-170000000000000000{n}.bak")))
            .collect();
        for path in &backups {
            fs::write(path, &data).unwrap();
        }
        fs::write(&backups[3], b"broken").unwrap();
        let other = root.join("App.test.other.6.34.0-12-1700000000000000000.bak");
        fs::write(&other, &data).unwrap();
        let list = scan(&exe, std::slice::from_ref(&offer), 0).unwrap();
        assert_eq!(list.items.len(), 4);
        assert_eq!(list.removed, 0);
        assert_eq!(list.cleanup_indices(2), vec![3]);
        assert!(list.cleanup_indices(0).is_empty());
        assert!(list.cleanup_indices(11).is_empty());
        assert!(list.items[0]
            .verification
            .as_ref()
            .unwrap_err()
            .contains("Tamanho"));
        let list = scan(&exe, &[offer], 2).unwrap();
        assert_eq!(list.removed, 1);
        assert!(!backups[0].exists() && other.exists());
        assert!(backups[1..].iter().all(|p| p.exists()));
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn restore_rechecks_changed_file_and_keeps_original() {
        let root = folder();
        let exe = root.join("App.exe");
        let backup = root.join("App.6.34.0-12-1700000000000000000.bak");
        let (offer, data) = fake_offer();
        fs::write(&backup, &data).unwrap();
        let item = scan(&exe, std::slice::from_ref(&offer), 0)
            .unwrap()
            .items
            .remove(0);
        let d = stage(&exe, &item, offer.clone()).unwrap();
        assert_eq!(fs::read(&d.path).unwrap(), data);
        drop(d);
        assert_eq!(fs::read(&backup).unwrap(), data);
        fs::write(&backup, vec![0; 100]).unwrap();
        assert!(stage(&exe, &item, offer).is_err());
        assert!(backup.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[ignore]
    fn previous_release_in_isolated_folder() {
        let root = folder();
        let exe = root.join("Teste.exe");
        fs::write(&exe, b"previous executable").unwrap();
        let backup = root.join("Teste.6.39.0-12-1700000000000000000.bak");
        fs::copy(std::env::var_os("DE_PREVIOUS_EXE").unwrap(), &backup).unwrap();
        let offers = catalog::archives().unwrap();
        let item = scan(&exe, &offers, 0).unwrap().items.remove(0);
        assert!(item.verification.is_ok());
        let offer = offers
            .into_iter()
            .find(|o| o.version == item.version)
            .unwrap();
        let d = stage(&exe, &item, offer).unwrap();
        let profile = root.join("DispositivosEthernet");
        fs::create_dir(&profile).unwrap();
        fs::write(
            profile.join("atualizacoes.json"),
            r#"{"check":false,"auto":false,"later":0}"#,
        )
        .unwrap();
        swap(&exe, d, |path, version| {
            let mut child = Command::new(path)
                .arg("--apos-atualizar")
                .env("LOCALAPPDATA", &root)
                .stdout(Stdio::piped())
                .spawn()
                .map_err(disk)?;
            let out = child.stdout.take().unwrap();
            let (tx, rx) = std::sync::mpsc::channel();
            thread::spawn(move || {
                let mut line = String::new();
                let _ = BufReader::new(out).read_line(&mut line);
                let _ = tx.send(line);
            });
            let ack = rx.recv_timeout(Duration::from_secs(60));
            let _ = child.kill();
            let _ = child.wait();
            if ack.unwrap_or_default().trim() != format!("READY {version}") {
                return Err("Sem confirmação".into());
            }
            Ok(())
        })
        .unwrap();
        assert!(backup.exists());
        assert!(fs::read_dir(&root).unwrap().flatten().any(|e| e
            .path()
            .extension()
            .is_some_and(|s| s == "bak")
            && e.metadata().unwrap().len() == 19));
        for _ in 0..100 {
            if fs::remove_dir_all(&root).is_ok() || !root.exists() {
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
        panic!("Perfil ainda em uso");
    }
    #[test]
    fn unavailable_backups_explain_reason_and_are_never_removed() {
        let root = folder();
        let exe = root.join("App.exe");
        let (offer, data) = fake_offer();
        for version in [CURRENT, "99.0.0", "5.0.0", "6.34.0"] {
            fs::write(
                root.join(format!("App.{version}-12-1700000000000000000.bak")),
                vec![1u8; data.len()],
            )
            .unwrap();
        }
        let list = scan(&exe, &[offer], 1).unwrap();
        assert_eq!(list.items.len(), 4);
        for (v, reason) in [
            (CURRENT, "Mesma"),
            ("99.0.0", "posterior"),
            ("5.0.0", "sem manifesto"),
            ("6.34.0", "SHA-256"),
        ] {
            let item = list.items.iter().find(|i| i.version == v).unwrap();
            assert!(item.verification.as_ref().unwrap_err().contains(reason));
            assert!(item.notes.is_empty() && item.path.exists());
        }
        fs::remove_dir_all(root).unwrap();
    }
}
