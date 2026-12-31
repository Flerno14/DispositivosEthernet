use super::{http, Result};
use ed25519_dalek::{Signature, VerifyingKey};
use serde::Deserialize;
use sha2::{Digest, Sha256};
const REPO: &str = "Flerno14/DispositivosEthernet";
pub(super) const CURRENT: &str = env!("CARGO_PKG_VERSION");
#[cfg(target_arch = "x86_64")]
pub(super) const ARCH: &str = "x64";
#[cfg(target_arch = "x86")]
pub(super) const ARCH: &str = "x86";
const BAD: &str = "Metadados de atualização inválidos. A instalação foi bloqueada.";
const KEY: &str = include_str!("../update-key.hex");
#[derive(Deserialize)]
struct Release {
    tag_name: String,
    prerelease: bool,
    draft: bool,
    assets: Vec<Asset>,
}
#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    state: String,
    digest: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    signed: String,
    signature: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    schema: String,
    version: String,
    notes: String,
    files: Vec<Binary>,
}
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub(super) struct Binary {
    pub arch: String,
    pub size: u64,
    pub sha256: String,
}
#[derive(Clone, Debug)]
pub(super) struct Offer {
    pub version: String,
    pub notes: String,
    pub file: Binary,
    pub url: String,
}
pub(super) fn version(v: &str) -> Result<[u32; 3]> {
    let mut iter = v.split('.');
    let mut out = [0; 3];
    for n in &mut out {
        let t = iter.next().ok_or(BAD)?;
        *n = t.parse().map_err(|_| BAD)?;
        if n.to_string() != t {
            return Err(BAD.into());
        }
    }
    if iter.next().is_some() {
        return Err(BAD.into());
    }
    Ok(out)
}
fn hex<const N: usize>(s: &str) -> Result<[u8; N]> {
    if s.len() != N * 2 || !s.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(BAD.into());
    }
    let mut out = [0; N];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).map_err(|_| BAD)?
    }
    Ok(out)
}
fn asset<'a>(r: &'a Release, name: &str) -> Result<&'a Asset> {
    let mut found = r.assets.iter().filter(|a| a.name == name);
    let a = found
        .next()
        .ok_or("Publicação ainda incompleta. Tente novamente mais tarde.")?;
    if found.next().is_some() || a.state != "uploaded" || a.size == 0 {
        return Err(BAD.into());
    }
    Ok(a)
}
fn url(v: &str, name: &str) -> String {
    format!("https://github.com/{REPO}/releases/download/R-{v}/{name}")
}
fn signed_manifest(bytes: &[u8], key: &str) -> Result<Manifest> {
    let envelope: Envelope = serde_json::from_slice(bytes).map_err(|_| BAD)?;
    let pk = VerifyingKey::from_bytes(&hex(key)?).map_err(|_| BAD)?;
    pk.verify_strict(
        envelope.signed.as_bytes(),
        &Signature::from_bytes(&hex(&envelope.signature)?),
    )
    .map_err(|_| "Assinatura Ed25519 inválida. O arquivo não será instalado.")?;
    let m: Manifest = serde_json::from_str(&envelope.signed).map_err(|_| BAD)?;
    if m.schema != "Flerno14/DispositivosEthernet/update/v1"
        || m.files.len() != 2
        || m.notes.len() > 16000
    {
        return Err(BAD.into());
    }
    version(&m.version)?;
    for arch in ["x64", "x86"] {
        let file = m.files.iter().find(|f| f.arch == arch).ok_or(BAD)?;
        hex::<32>(&file.sha256)?;
        if file.size == 0 || file.size > 512 * 1024 * 1024 {
            return Err(BAD.into());
        }
    }
    Ok(m)
}
pub(super) fn archives() -> Result<Vec<Offer>> {
    include_str!("archives.jsonl")
        .lines()
        .map(|line| {
            let m = signed_manifest(line.as_bytes(), KEY.trim())?;
            let file = m.files.into_iter().find(|f| f.arch == ARCH).ok_or(BAD)?;
            Ok(Offer {
                version: m.version,
                notes: m.notes,
                file,
                url: String::new(),
            })
        })
        .collect()
}
fn verify(bytes: &[u8], key: &str, r: &Release, v: &str, arch: &str) -> Result<Offer> {
    let m = signed_manifest(bytes, key)?;
    if m.version != v {
        return Err(BAD.into());
    }
    let mut result = None;
    for cpu in ["x64", "x86"] {
        let file = m.files.iter().find(|f| f.arch == cpu).ok_or(BAD)?;
        let name = format!("DispositivosEthernet-{v}-{cpu}.exe");
        let a = asset(r, &name)?;
        hex::<32>(&file.sha256)?;
        if file.size != a.size
            || file.size > 512 * 1024 * 1024
            || a.digest
                .as_deref()
                .is_some_and(|d| !d.eq_ignore_ascii_case(&format!("sha256:{}", file.sha256)))
        {
            return Err(BAD.into());
        }
        if cpu == arch {
            result = Some(Offer {
                version: v.into(),
                file: file.clone(),
                notes: m.notes.clone(),
                url: url(v, &name),
            })
        }
    }
    result.ok_or(BAD.into())
}
fn newer<'a>(r: &'a Release, current: &str) -> Result<Option<&'a str>> {
    if r.prerelease || r.draft {
        return Ok(None);
    }
    let v = r.tag_name.strip_prefix("R-").ok_or(BAD)?;
    Ok((version(v)? > version(current)?).then_some(v))
}
pub(super) fn release_url(v: &str) -> Option<String> {
    version(v).ok()?;
    Some(format!("https://github.com/{REPO}/releases/tag/R-{v}"))
}
#[cfg(test)]
fn check(current: &str) -> Result<Option<Offer>> {
    lookup(current).map(|(_, offer)| offer)
}
pub(super) fn lookup(current: &str) -> Result<(String, Option<Offer>)> {
    let data = http::bytes(
        format!("https://api.github.com/repos/{REPO}/releases/latest"),
        1024 * 1024,
    )?;
    let r: Release = serde_json::from_slice(&data).map_err(|_| BAD)?;
    let Some(v) = newer(&r, current)? else {
        if r.prerelease || r.draft {
            return Err(BAD.into());
        }
        return Ok((r.tag_name[2..].to_string(), None));
    };
    let name = "atualizacao.json";
    let a = asset(&r, name)?;
    if a.size > 65536 {
        return Err(BAD.into());
    }
    let bytes = http::bytes(url(v, name), a.size)?;
    if bytes.len() as u64 != a.size
        || a.digest.as_deref().is_some_and(|d| {
            !d.eq_ignore_ascii_case(&format!("sha256:{:x}", Sha256::digest(&bytes)))
        })
    {
        return Err(BAD.into());
    }
    verify(&bytes, KEY.trim(), &r, v, ARCH).map(|offer| (v.into(), Some(offer)))
}
#[cfg(test)]
mod tests;
