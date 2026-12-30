use super::*;
mod pilot;
use std::net::TcpListener;
use std::thread;

fn camera() -> Preview {
    let mut p = Preview::new(Device {
        ip: "127.0.0.1".into(),
        source: "Test".into(),
        web: "http://127.0.0.1".into(),
        mac: String::new(),
        model: String::new(),
        info: Default::default(),
        outside: false,
        onvif: String::new(),
    });
    p.rtsp = true;
    p.user = "demo".into();
    p.password = "x@#%/?'_".into();
    p
}

#[test]
fn private_input_and_fixed_target() {
    let mut p = camera();
    let input = script(&p, Ipv4Addr::LOCALHOST).unwrap();
    assert!(input
        .contains("demo:x%40%23%25%2F%3F%27_@127.0.0.1:554/cam/realmonitor?channel=1&subtype=1"));
    assert!(!decoder(std::path::Path::new("ffmpeg"), false)
        .get_args()
        .any(|s| s.to_string_lossy().contains("demo")));
    p.profile = 0;
    p.channel = 3;
    assert!(path(&p).unwrap().ends_with("channel=3&subtype=0"));
    p.custom = true;
    for invalid in [
        "rtsp://192.0.2.1/",
        "//192.0.2.1",
        "/test'\nfile a",
        "/x\\y",
        "/abc@xyz",
        "/foo bar",
    ] {
        p.path = invalid.into();
        assert!(path(&p).is_err());
    }
    p.path = "/Streaming/Channels/101".into();
    assert!(path(&p).is_ok());
}
#[test]
fn bounded_ppm() {
    let image = frame(&mut Cursor::new(b"P6\n1 1\n255\n\xff\x00\x00")).unwrap();
    assert_eq!(image.pixels[0], Color32::RED);
    for invalid in [
        "P6\n2000 720\n255\n",
        "P6\n1280 0\n255\n",
        "P6\n2 1\n255\nabc",
        "P6\n1 1\n64\nabc",
    ] {
        assert!(frame(&mut Cursor::new(invalid.as_bytes())).is_err());
    }
}

// One generated key frame, repeated over a loopback-only RTSP/RTP TCP connection.
fn sample(hevc: bool) -> Vec<Vec<u8>> {
    sample_size(hevc, "color=c=red:s=160x96:r=15")
}
fn sample_size(hevc: bool, source: &str) -> Vec<Vec<u8>> {
    let exe = prepare().unwrap();
    let mut file = OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&exe)
        .unwrap();
    verify(&mut file).unwrap();
    let data = Command::new(exe)
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            source,
            "-frames:v",
            "1",
            "-threads",
            "1",
            "-c:v",
            if hevc { "libx265" } else { "libx264" },
            "-preset",
            "ultrafast",
            "-f",
            if hevc { "hevc" } else { "h264" },
            "pipe:1",
        ])
        .output()
        .unwrap();
    assert!(data.status.success());
    let bytes = data.stdout;
    let starts: Vec<_> = bytes
        .windows(3)
        .enumerate()
        .filter_map(|(n, w)| (w == [0, 0, 1]).then_some(n))
        .chain([bytes.len()])
        .collect();
    let mut units = Vec::new();
    for pair in starts.windows(2) {
        let mut unit = bytes[pair[0] + 3..pair[1]].to_vec();
        while unit.last() == Some(&0) {
            unit.pop();
        }
        if hevc && unit[0] >> 1 == 39 || !hevc && unit[0] & 31 == 6 {
            continue;
        }
        assert!(unit.len() < 1400);
        units.push(unit);
    }
    assert!(units.len() >= 3);
    units
}
fn serve(listener: TcpListener, hevc: bool, units: Vec<Vec<u8>>) -> std::io::Result<()> {
    serve_until(listener, hevc, units, None)
}
fn serve_until(
    listener: TcpListener,
    hevc: bool,
    units: Vec<Vec<u8>>,
    stop: Option<Arc<std::sync::atomic::AtomicBool>>,
) -> std::io::Result<()> {
    let (mut socket, _) = listener.accept()?;
    socket.set_read_timeout(Some(Duration::from_secs(10)))?;
    socket.set_write_timeout(Some(Duration::from_secs(3)))?;
    let mut reader = BufReader::new(socket.try_clone()?);
    let mut seq = 0u16;
    loop {
        let mut request = String::new();
        if reader.read_line(&mut request)? == 0 {
            return Ok(());
        }
        let mut cseq = String::new();
        let mut authorized = false;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line)?;
            if line.trim().is_empty() {
                break;
            }
            if line.starts_with("CSeq:") {
                cseq = line;
            } else if line.starts_with("Authorization:") {
                assert!(
                    line.trim() == "Authorization: Basic ZGVtbzp4QCMlLz8nXw==",
                    "synthetic RTSP login did not round trip"
                );
                authorized = true;
            }
        }
        let extra: String;
        let mut body = String::new();
        let method = request.split_whitespace().next().unwrap();
        match method {
            "OPTIONS" => extra = "Public: OPTIONS, DESCRIBE, SETUP, PLAY, TEARDOWN\r\n".into(),
            "DESCRIBE" if !authorized => {
                write!(socket,"RTSP/1.0 401 Unauthorized\r\n{cseq}WWW-Authenticate: Basic realm=\"Test\"\r\nContent-Length: 0\r\n\r\n")?;
                continue;
            }
            "DESCRIBE" => {
                extra = "Content-Type: application/sdp\r\n".into();
                body=format!("v=0\r\no=- 1 1 IN IP4 127.0.0.1\r\ns=Test\r\nc=IN IP4 127.0.0.1\r\nt=0 0\r\na=control:*\r\nm=video 0 RTP/AVP 96\r\na=rtpmap:96 {}/90000\r\na=control:trackID=0\r\n",if hevc{"H265"}else{"H264"});
            }
            "SETUP" => {
                extra = "Transport: RTP/AVP/TCP;unicast;interleaved=0-1\r\nSession: 1234\r\n".into()
            }
            "PLAY" => extra = "Session: 1234\r\n".into(),
            _ => return Ok(()),
        }
        write!(
            socket,
            "RTSP/1.0 200 OK\r\n{cseq}{extra}Content-Length: {}\r\n\r\n{body}",
            body.len()
        )?;
        if method == "PLAY" {
            break;
        }
    }
    for i in 0..360u32 {
        if stop
            .as_ref()
            .is_some_and(|s| s.load(std::sync::atomic::Ordering::Relaxed))
        {
            break;
        }
        for (j, unit) in units.iter().enumerate() {
            let mut packet = vec![b'$', 0];
            packet.extend_from_slice(&((12 + unit.len()) as u16).to_be_bytes());
            packet.extend([128, if j + 1 == units.len() { 224 } else { 96 }]);
            packet.extend_from_slice(&seq.to_be_bytes());
            packet.extend_from_slice(&(i * 6000).to_be_bytes());
            packet.extend([1, 2, 3, 4]);
            packet.extend_from_slice(unit);
            socket.write_all(&packet)?;
            seq += 1;
        }
        thread::sleep(Duration::from_millis(if stop.is_some() { 67 } else { 35 }));
    }
    Ok(())
}
fn playback(hevc: bool) {
    let data = sample(hevc);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut p = camera();
    p.port = listener.local_addr().unwrap().port();
    let server = thread::spawn(move || serve(listener, hevc, data));
    let ctx = egui::Context::default();
    let link = Link {
        id: "test".into(),
        up: true,
        ip: "127.0.0.1".into(),
        ..Default::default()
    };
    let stream = start(&p, &link, ctx.clone()).unwrap();
    let start_time = Instant::now();
    let mut received = 0;
    while start_time.elapsed() < Duration::from_secs(12) {
        if let Some(result) = stream.slot.lock().unwrap().take() {
            let img = result.unwrap();
            assert_eq!(img.size, [160, 96]);
            assert!(img.pixels[0].r() > 215 && img.pixels[0].b() < 30);
            received += 1;
            if received >= 3 {
                break;
            }
        }
        thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(received, 3);
    p.stream = Some(stream);
    while start_time.elapsed() < Duration::from_secs(12) && p.texture.is_none() {
        p.poll(&ctx).unwrap();
        thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(p.texture.as_ref().unwrap().size(), [160, 96]);
    assert_eq!(p.codec(), if hevc { "H.265" } else { "H.264" });
    p.stop();
    let _ = server.join().unwrap();
    assert!(p.stream.is_none() && p.texture.is_none() && p.password.is_empty());
}
#[test]
#[ignore = "Vídeo sintético com o FFmpeg incorporado"]
fn loopback_h264() {
    playback(false);
}
#[test]
#[ignore = "Vídeo sintético com o FFmpeg incorporado"]
fn loopback_h265() {
    playback(true);
}

#[test]
fn recovery_rejects_unsafe_time_and_repeated_pts() {
    assert!(timestamp(&json!("2026_12_22_13_21_00")).is_some());
    assert!(timestamp(&json!("2026_12_22_13_21_0'")).is_none());
    assert_eq!(
        frame_count("#tb 0: 1/25\n0,0,0,100\n0,0,0,200\n0,1,1,100"),
        2
    );
}
#[test]
#[ignore = "Dois fluxos sintéticos locais para conferir mídia após reinício"]
fn recovery_decodes_live_and_recorded() {
    let data = sample(true);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let p = camera();
    let q = json!({"user":p.user,"password":p.password,"previous":"127.0.0.1","local":"127.0.0.1","rtspPort":port});
    let mut record = json!({"ip":"127.0.0.1","card":"growing","from":"2026_12_22_13_21_00","to":"2026_12_22_13_21_14"});
    let server = thread::spawn(move || {
        let _ = serve(listener.try_clone().unwrap(), true, data.clone());
        let _ = serve(listener, true, data);
    });
    verify_media(&q, &mut record).unwrap();
    assert!(record["live"].as_u64().unwrap_or(0) >= 3, "{record}");
    assert!(record["playback"].as_u64().unwrap_or(0) >= 3, "{record}");
    server.join().unwrap();
}
