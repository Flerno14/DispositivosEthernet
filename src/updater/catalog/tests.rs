use super::*;
use ed25519_dalek::{Signer, SigningKey};
use serde_json::json;
fn release(v: &str) -> Release {
    Release {
        tag_name: format!("R-{v}"),
        prerelease: false,
        draft: false,
        assets: ["x64", "x86"]
            .map(|a| Asset {
                name: format!("DispositivosEthernet-{v}-{a}.exe"),
                size: 100,
                state: "uploaded".into(),
                digest: None,
            })
            .into(),
    }
}
#[test]
fn stable_only() {
    let mut r = release("6.10.0");
    assert_eq!(newer(&r, "6.9.9").unwrap(), Some("6.10.0"));
    assert!(newer(&r, "6.10.0").unwrap().is_none());
    assert!(newer(&r, "7.0.0").unwrap().is_none());
    r.draft = true;
    assert!(newer(&r, "5.0.0").unwrap().is_none());
    r.draft = false;
    r.prerelease = true;
    assert!(newer(&r, "5.0.0").unwrap().is_none());
    for v in ["1.2", "1.2.3.4", "v1.0.0", "1.0.0-rc", "01.0.0"] {
        assert!(version(v).is_err())
    }
}
#[test]
fn signed_catalog() {
    let key = SigningKey::from_bytes(&[7; 32]);
    let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let pk = hex(key.verifying_key().as_bytes());
    let signed=json!({"schema":"Flerno14/DispositivosEthernet/update/v1","version":CURRENT,"notes":"Atualização","files":(["x64","x86"].map(|arch|json!({"arch":arch,"size":100,"sha256":"ab".repeat(32)})))}).to_string();
    let sig = hex(&key.sign(signed.as_bytes()).to_bytes());
    let bytes = json!({"signed":signed,"signature":sig}).to_string();
    let mut r = release(CURRENT);
    for cpu in ["x64", "x86"] {
        assert_eq!(
            verify(bytes.as_bytes(), &pk, &r, CURRENT, cpu)
                .unwrap()
                .file
                .arch,
            cpu
        );
    }
    assert!(verify(
        bytes.replace("Atualização", "Falsa").as_bytes(),
        &pk,
        &r,
        CURRENT,
        ARCH
    )
    .is_err());
    assert!(verify(bytes.as_bytes(), KEY.trim(), &r, CURRENT, ARCH).is_err());
    assert!(verify(bytes.as_bytes(), &pk, &r, "0.0.0", ARCH).is_err());
    r.assets[0].size += 1;
    assert!(verify(bytes.as_bytes(), &pk, &r, CURRENT, ARCH).is_err());
    r.assets.pop();
    assert!(verify(bytes.as_bytes(), &pk, &r, CURRENT, ARCH).is_err());
}
#[test]
#[ignore]
fn signed_package() {
    let mut r = release(CURRENT);
    for a in &mut r.assets {
        let data = std::fs::read(format!("pacote/{}", a.name)).unwrap();
        a.size = data.len() as u64;
        a.digest = Some(format!("sha256:{:x}", Sha256::digest(data)));
    }
    verify(
        &std::fs::read("pacote/atualizacao.json").unwrap(),
        KEY.trim(),
        &r,
        CURRENT,
        ARCH,
    )
    .unwrap();
}
#[test]
#[ignore]
fn public_lookup() {
    assert!(check(CURRENT).unwrap().is_none());
}
#[test]
#[ignore]
fn published_release_roundtrip() {
    let o = check("0.0.0").unwrap().unwrap();
    assert_eq!(o.version, CURRENT);
    let d = super::super::install::download(o, Default::default()).unwrap();
    let path = d.path.clone();
    drop(d);
    assert!(!path.exists());
}
