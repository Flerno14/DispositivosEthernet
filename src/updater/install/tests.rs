use super::*;
fn staged(path: PathBuf, data: &[u8]) -> Download {
    fs::write(&path, data).unwrap();
    Download {
        path,
        offer: Offer {
            version: CURRENT.into(),
            url: String::new(),
            notes: String::new(),
            file: Binary {
                arch: ARCH.into(),
                size: data.len() as u64,
                sha256: format!("{:x}", Sha256::digest(data)),
            },
        },
    }
}
#[test]
fn rollback_and_integrity() {
    let root = std::env::temp_dir().join(unique());
    fs::create_dir(&root).unwrap();
    let exe = root.join("app.exe");
    fs::write(&exe, b"old").unwrap();
    let part = root.join("app.part");
    let mut pe = [0; 100];
    pe[..2].copy_from_slice(b"MZ");
    pe[60] = 64;
    pe[64..66].copy_from_slice(b"PE");
    pe[68..70].copy_from_slice(&if ARCH == "x64" { 0x8664u16 } else { 0x14c }.to_le_bytes());
    let d = staged(part.clone(), &pe);
    fs::write(&part, [0; 100]).unwrap();
    assert!(swap(&exe, d, |_, _| panic!()).is_err());
    let mut wrong = pe;
    wrong[68] ^= 1;
    assert!(swap(&exe, staged(part.clone(), &wrong), |_, _| panic!()).is_err());
    assert!(
        swap(&exe, staged(part.clone(), &pe), |_, _| Err("boot".into()))
            .unwrap_err()
            .contains("restaurada")
    );
    assert_eq!(fs::read(&exe).unwrap(), b"old");
    swap(&exe, staged(part, &pe), |_, _| Ok(())).unwrap();
    assert_eq!(fs::read(&exe).unwrap(), pe);
    assert_eq!(fs::read_dir(&root).unwrap().count(), 2);
    fs::remove_dir_all(root).unwrap();
}
#[test]
#[ignore]
fn live_swap() {
    let exe = std::env::current_exe().unwrap();
    if std::env::var_os("DE_SWAP_TEST_PATH").is_none() {
        let root = std::env::temp_dir().join(unique());
        fs::create_dir(&root).unwrap();
        let copy = root.join("Teste atualização.exe");
        fs::copy(exe, &copy).unwrap();
        let status = Command::new(&copy)
            .args([
                "--ignored",
                "--exact",
                "updater::install::tests::live_swap",
                "--nocapture",
            ])
            .env("DE_SWAP_TEST_PATH", &copy)
            .env("LOCALAPPDATA", &root)
            .status()
            .unwrap();
        assert!(status.success());
        assert!(fs::read_dir(&root)
            .unwrap()
            .flatten()
            .any(|e| e.path().extension().is_some_and(|s| s == "bak")));
        // Windows may still be releasing the test image and the isolated profile.
        for _ in 0..100 {
            match fs::remove_dir_all(&root) {
                Ok(()) => return,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
                Err(e) if matches!(e.raw_os_error(), Some(5 | 32 | 145)) => {
                    thread::sleep(Duration::from_millis(100));
                }
                Err(e) => panic!("{e}"),
            }
        }
        fs::remove_dir_all(root).unwrap();
        return;
    }
    assert_eq!(
        exe,
        PathBuf::from(std::env::var_os("DE_SWAP_TEST_PATH").unwrap())
    );
    let data = fs::read(format!("pacote/DispositivosEthernet-{CURRENT}-{ARCH}.exe")).unwrap();
    let part = exe.with_extension("part");
    assert!(
        swap(&exe, staged(part.clone(), &data), |_, _| Err("boot".into()))
            .unwrap_err()
            .contains("restaurada")
    );
    swap(&exe, staged(part, &data), |path, version| {
        let mut child = Command::new(path)
            .arg("--apos-atualizar")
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
}
