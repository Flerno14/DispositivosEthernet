use super::*;
#[cfg(test)]
mod tests;
use std::{
    fs::{File, OpenOptions},
    io::{BufRead, Read},
    net::{Ipv4Addr, UdpSocket},
    os::windows::fs::OpenOptionsExt,
    path::PathBuf,
    ptr,
};
use windows_sys::Win32::Security::Cryptography::*;

#[cfg(target_arch = "x86")]
mod media {
    pub const SHA: &str = "44f186a9ba8d2a36179ff45d7a56591f9ddbca3729c6e551c3a4964accb6d864";
    pub const SIZE: u64 = 115594254;
    pub const VERSION: &str = "8.1.4-41 · x86";
    pub const DIRECTORY: &str = "8.1.4-41-ffe6cbcbb3-x86";
    pub const FFMPEG_GZ: &[u8] =
        include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/ffmpeg-x86.gz"));
}
#[cfg(target_arch = "x86_64")]
mod media {
    pub const SHA: &str = "3256173f3f8bffd7df12227c68adf68025edb1832273a9530688a7bb1ed8edec";
    pub const SIZE: u64 = 105423872;
    pub const VERSION: &str = "9.0.2 · x64";
    pub const DIRECTORY: &str = "9.0.2";
    pub const FFMPEG_GZ: &[u8] =
        include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/ffmpeg-x64.gz"));
}
use media::*;
const MISSING:&str="Não foi possível acessar o FFmpeg no perfil local. Verifique espaço, permissões e notificações de segurança.";
const INTERRUPTED: &str =
    "Sem vídeo RTSP. Confira acesso, canal, perfil, porta e caminho da câmera.";

fn executable() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|p| {
        PathBuf::from(p)
            .join(r"DispositivosEthernet\video")
            .join(DIRECTORY)
            .join("ffmpeg.exe")
    })
}
fn validated(path: &std::path::Path) -> Result<File, String> {
    let mut file = OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(path)
        .map_err(|_| MISSING)?;
    if file.metadata().map_err(|_| MISSING)?.len() != SIZE {
        return Err("FFmpeg com tamanho inesperado. Reprodução bloqueada.".into());
    }
    verify(&mut file)?;
    Ok(file)
}
fn provision(path: &std::path::Path) -> Result<(), String> {
    static LOCK: Mutex<()> = Mutex::new(());
    let _guard = LOCK.lock().map_err(|_| MISSING)?;
    if path.try_exists().map_err(|_| MISSING)? {
        return validated(path).map(drop);
    }
    let dir = path.parent().ok_or(MISSING)?;
    std::fs::create_dir_all(dir).map_err(|_| MISSING)?;
    let temp = dir.join(format!(
        "ffmpeg-{}-{}.tmp",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    let mut output = OpenOptions::new()
        .create_new(true)
        .write(true)
        .share_mode(0)
        .open(&temp)
        .map_err(|_| MISSING)?;
    let result = (|| {
        let mut input = flate2::read::GzDecoder::new(FFMPEG_GZ).take(SIZE + 1);
        let written = std::io::copy(&mut input, &mut output).map_err(|_| MISSING)?;
        if written != SIZE {
            return Err("FFmpeg incorporado incompleto.".into());
        }
        output.sync_all().map_err(|_| MISSING)?;
        drop(output);
        drop(validated(&temp)?);
        // Publish atomically without overwriting another instance's verified file.
        match std::fs::hard_link(&temp, path) {
            Ok(()) => (),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => (),
            Err(_) => return Err(MISSING.into()),
        }
        validated(path).map(drop)
    })();
    let _ = std::fs::remove_file(temp);
    result
}
fn prepare() -> Result<PathBuf, String> {
    let path = executable().ok_or(MISSING)?;
    provision(&path)?;
    Ok(path)
}
pub(crate) fn diagnosis() -> String {
    match prepare() {
        Ok(_) => format!("{VERSION} · incorporado · SHA-256 validado"),
        Err(e) => e,
    }
}
enum Preparation {
    Idle,
    Running,
    Done(Result<(), String>),
}
static STATUS: Mutex<Preparation> = Mutex::new(Preparation::Idle);
pub(super) fn ready() -> bool {
    matches!(*STATUS.lock().unwrap(), Preparation::Done(Ok(())))
}
pub(super) fn preparation_ui(ui: &mut egui::Ui) {
    let mut status = STATUS.lock().unwrap();
    if matches!(*status, Preparation::Idle) {
        *status = Preparation::Running;
        let ctx = ui.ctx().clone();
        std::thread::spawn(move || {
            let result = prepare().map(drop);
            *STATUS.lock().unwrap() = Preparation::Done(result);
            ctx.request_repaint();
        });
    }
    match &*status {
        Preparation::Running => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Preparando o FFmpeg incorporado…");
            });
        }
        Preparation::Done(Ok(())) => {
            ui.horizontal(|ui| {
                ui.label("FFmpeg incorporado pronto.");
            });
        }
        Preparation::Done(Err(e)) => {
            ui.colored_label(NEW_DEVICE, e);
            if ui.button("Verificar novamente").clicked() {
                *status = Preparation::Idle;
                ui.ctx().request_repaint();
            }
        }
        _ => {}
    }
}

// The file stays locked against replacement until the decoder starts.
fn verify(file: &mut File) -> Result<(), String> {
    if digest(file)? != SHA {
        return Err("O componente de vídeo não passou na verificação SHA-256.".into());
    }
    Ok(())
}
pub(crate) fn digest(mut file: impl Read) -> Result<String, String> {
    let err = "O componente de vídeo não passou na verificação SHA-256.";
    let mut alg = ptr::null_mut();
    let mut hash = ptr::null_mut();
    let mut digest = [0u8; 32];
    let mut buf = vec![0u8; 256 * 1024];
    unsafe {
        if BCryptOpenAlgorithmProvider(&mut alg, BCRYPT_SHA256_ALGORITHM, ptr::null(), 0) < 0 {
            return Err(err.into());
        }
        let result = (|| -> Result<(), String> {
            if BCryptCreateHash(alg, &mut hash, ptr::null_mut(), 0, ptr::null(), 0, 0) < 0 {
                return Err(err.into());
            }
            loop {
                let n = file.read(&mut buf).map_err(|_| err)?;
                if n == 0 {
                    break;
                }
                if BCryptHashData(hash, buf.as_ptr(), n as u32, 0) < 0 {
                    return Err(err.into());
                }
            }
            if BCryptFinishHash(hash, digest.as_mut_ptr(), 32, 0) < 0 {
                return Err(err.into());
            }
            Ok(())
        })();
        if !hash.is_null() {
            BCryptDestroyHash(hash);
        }
        BCryptCloseAlgorithmProvider(alg, 0);
        result?;
    }
    Ok(digest
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>())
}
fn escape(value: &str) -> String {
    let mut out = String::new();
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}
pub(super) fn path(p: &Preview) -> Result<String, String> {
    if p.port == 0 || !(1..=256).contains(&p.channel) {
        return Err("Confira o canal e a porta RTSP.".into());
    }
    let text = if p.custom {
        p.path.trim().to_owned()
    } else {
        format!(
            "/cam/realmonitor?channel={}&subtype={}",
            p.channel,
            p.profile.min(1)
        )
    };
    if !text.starts_with('/')
        || text.starts_with("//")
        || text.contains("://")
        || text.len() > 512
        || !text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/._~-?&=%:+,;".contains(&b))
    {
        return Err(
            "Use apenas o caminho iniciado por /, sem IP, credenciais, espaços ou aspas.".into(),
        );
    }
    Ok(text)
}
fn script(p: &Preview, ip: Ipv4Addr) -> Result<String, String> {
    let user = p.user.trim();
    if user.is_empty()
        || p.password.is_empty()
        || user.contains(':')
        || user.chars().chain(p.password.chars()).any(char::is_control)
    {
        return Err("Confira o usuário e a senha do vídeo.".into());
    }
    let url = format!(
        "rtsp://{}:{}@{}:{}{}",
        escape(user),
        escape(&p.password),
        ip,
        p.port,
        path(p)?
    );
    if url.len() > 1800 {
        return Err("Endereço RTSP muito longo.".into());
    }
    // ffconcat is generated entirely here. No user-supplied directive or filename.
    Ok(format!("ffconcat version 1.0\nfile '{url}'\noption rtsp_transport tcp\noption allowed_media_types video\noption timeout 8000000\noption analyzeduration 1500000\noption probesize 3000000\n"))
}

fn header(input: &mut impl BufRead) -> Result<String, String> {
    let mut line = String::new();
    input
        .take(48)
        .read_line(&mut line)
        .map_err(|_| INTERRUPTED)?;
    if !line.ends_with('\n') {
        return Err(INTERRUPTED.into());
    }
    Ok(line.trim().into())
}
fn frame(input: &mut impl BufRead) -> Result<egui::ColorImage, String> {
    if header(input)? != "P6" {
        return Err(INTERRUPTED.into());
    }
    let dimensions = header(input)?;
    let mut dims = dimensions.split_whitespace().map(|v| v.parse::<usize>());
    let (Some(Ok(w)), Some(Ok(h)), None) = (dims.next(), dims.next(), dims.next()) else {
        return Err(INTERRUPTED.into());
    };
    if w == 0 || h == 0 || w > 1280 || h > 720 || header(input)? != "255" {
        return Err("Quadro de vídeo inválido.".into());
    }
    let mut rgb = vec![0u8; w * h * 3];
    input.read_exact(&mut rgb).map_err(|_| INTERRUPTED)?;
    Ok(egui::ColorImage::from_rgb([w, h], &rgb))
}
pub(super) fn receive(
    mut input: impl BufRead,
    mut show: impl FnMut(egui::ColorImage),
) -> Result<(), String> {
    loop {
        show(frame(&mut input)?);
    }
}
fn decoder(path: &std::path::Path, small: bool) -> Command {
    let filter = if small {
        "fps=6,scale=w='min(iw,640)':h='min(ih,360)':force_original_aspect_ratio=decrease:flags=fast_bilinear"
    } else {
        "fps=12,scale=w='min(iw,1280)':h='min(ih,720)':force_original_aspect_ratio=decrease:flags=fast_bilinear"
    };
    let mut cmd = Command::new(path);
    cmd.creation_flags(0x08000000)
        .env_remove("FFREPORT")
        .env_remove("HTTP_PROXY")
        .env_remove("HTTPS_PROXY")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .args([
            "-hide_banner",
            "-loglevel",
            "info",
            "-nostats",
            "-threads",
            "2",
            "-nostdin",
            "-f",
            "concat",
            "-safe",
            "0",
            "-protocol_whitelist",
            "pipe,rtsp,tcp,rtp",
            "-analyzeduration",
            "1500000",
            "-probesize",
            "3000000",
            "-i",
            "pipe:0",
            "-map",
            "0:v:0",
            "-an",
            "-sn",
            "-dn",
            "-vf",
            filter,
            "-c:v",
            "ppm",
            "-pix_fmt",
            "rgb24",
            "-f",
            "image2pipe",
            "pipe:1",
        ]);
    cmd
}
pub(super) fn start(p: &Preview, link: &Link, ctx: egui::Context) -> Result<Stream, String> {
    let ip = p
        .device
        .ip
        .parse::<Ipv4Addr>()
        .map_err(|_| "Endereço IPv4 inválido.")?;
    if p.device.conflict()
        || !p.device.detail("inventory_issue").is_empty()
        || ip.is_unspecified()
        || ip.is_multicast()
        || ip.is_broadcast()
        || !link.usable()
    {
        return Err("Confira a identidade e a conexão do equipamento.".into());
    }
    let input = script(p, ip)?;
    // Query Windows routing without sending a datagram.
    let route = UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| {
            s.connect((ip, p.port))?;
            s.local_addr()
        })
        .map_err(|_| "Sem rota para a câmera.")?;
    if route.ip().to_string() != link.ip {
        return Err("A rota do Windows usa outra interface. Confira a conexão selecionada.".into());
    }
    let exe = executable().ok_or(MISSING)?;
    if !exe.try_exists().map_err(|_| MISSING)? {
        prepare()?;
    }
    let _lock = validated(&exe)?;
    let child = decoder(&exe, p.small)
        .spawn()
        .map_err(|_| "O Windows não iniciou o decodificador RTSP.")?;
    Stream::attach(child, input.as_bytes(), true, p.small, ctx)
}

// Decode a bounded sample. Only frame timestamps and hashes reach the pipe.
fn frame_count(data: &str) -> usize {
    let mut prev = None;
    let mut n = 0;
    for line in data.lines().filter(|s| s.starts_with("0,")) {
        let Some(pts) = line
            .split(',')
            .nth(2)
            .and_then(|s| s.trim().parse::<i64>().ok())
        else {
            continue;
        };
        if prev.is_none_or(|old| pts > old) {
            n += 1;
            prev = Some(pts);
        }
    }
    n
}
fn sample_frames(exe: &std::path::Path, input: &str) -> Option<usize> {
    let mut child = Command::new(exe)
        .creation_flags(0x08000000)
        .env_remove("FFREPORT")
        .env_remove("HTTP_PROXY")
        .env_remove("HTTPS_PROXY")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .args([
            "-nostdin",
            "-loglevel",
            "error",
            "-threads",
            "2",
            "-f",
            "concat",
            "-safe",
            "0",
            "-protocol_whitelist",
            "pipe,rtsp,tcp,rtp",
            "-analyzeduration",
            "1500000",
            "-probesize",
            "3000000",
            "-i",
            "pipe:0",
            "-map",
            "0:v:0",
            "-an",
            "-sn",
            "-dn",
            "-t",
            "7",
            "-frames:v",
            "360",
            "-vf",
            "scale=160:-2",
            "-fps_mode",
            "passthrough",
            "-f",
            "framehash",
            "pipe:1",
        ])
        .spawn()
        .ok()?;
    let mut out = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut data = String::new();
        out.by_ref().take(65536).read_to_string(&mut data).ok()?;
        Some(frame_count(&data))
    });
    let sent = child
        .stdin
        .take()
        .is_some_and(|mut pipe| pipe.write_all(input.as_bytes()).is_ok());
    let began = Instant::now();
    let success = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if sent && began.elapsed() < Duration::from_secs(21) => {
                std::thread::sleep(Duration::from_millis(100))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    let count = reader.join().ok()??;
    (success && count >= 3).then_some(count)
}
fn timestamp(v: &Value) -> Option<&str> {
    let s = v.as_str()?;
    (s.len() == 19
        && s.bytes().enumerate().all(|(i, c)| {
            if [4, 7, 10, 13, 16].contains(&i) {
                c == b'_'
            } else {
                c.is_ascii_digit()
            }
        }))
    .then_some(s)
}
pub(crate) fn verify_media(q: &Value, record: &mut Value) -> Option<()> {
    if record["ip"] != q["previous"] {
        return None;
    }
    let ip = q["previous"].as_str()?.parse::<Ipv4Addr>().ok()?;
    let port = u16::try_from(q["rtspPort"].as_u64()?).ok()?;
    let route = UdpSocket::bind("0.0.0.0:0").ok()?;
    route.connect((ip, port)).ok()?;
    if route.local_addr().ok()?.ip().to_string() != q["local"].as_str()? {
        return None;
    }
    let exe = prepare().ok()?;
    let _file = validated(&exe).ok()?;
    let mut p = Preview::new(Device {
        ip: ip.to_string(),
        info: Default::default(),
        mac: String::new(),
        model: String::new(),
        web: String::new(),
        source: String::new(),
        onvif: String::new(),
        outside: false,
    });
    p.port = port;
    p.profile = 0;
    p.user = q["user"].as_str()?.into();
    p.password = q["password"].as_str()?.into();
    record["live"] = json!(sample_frames(&exe, &script(&p, ip).ok()?));
    if record["card"] == "growing" {
        let from = timestamp(&record["from"])?;
        let to = timestamp(&record["to"])?;
        if from >= to {
            return None;
        }
        p.custom = true;
        p.path = format!("/cam/playback?channel=1&starttime={from}&endtime={to}");
        record["playback"] = json!(sample_frames(&exe, &script(&p, ip).ok()?));
    }
    Some(())
}
