use super::*;
use std::collections::VecDeque;

#[derive(Default)]
pub(super) struct Signals {
    pub codec: Option<&'static str>,
    pub fault: Option<&'static str>,
}
impl Signals {
    // Only constant labels leave this parser. FFmpeg output can contain credentials.
    fn parse(&mut self, line: &str) {
        let lower = line.to_ascii_lowercase();
        if lower.contains("stream #") && lower.contains("video: ") {
            if lower.contains("video: h264") {
                self.codec = Some("H.264");
            }
            if lower.contains("video: hevc") {
                self.codec = Some("H.265");
            }
            if lower.contains("video: mjpeg") {
                self.codec = Some("MJPEG");
            }
        }
        for (part, reason) in [
            (
                "401 unauthorized",
                "Acesso RTSP recusado. Confira a conta de vídeo.",
            ),
            ("403 forbidden", "Permissão RTSP negada."),
            (
                "404 not found",
                "Caminho RTSP não encontrado. Confira o canal e o fluxo.",
            ),
            (
                "connection refused",
                "Conexão RTSP recusada. Confira a porta e o serviço.",
            ),
            ("timed out", "Tempo esgotado ao aguardar o vídeo RTSP."),
            (
                "461 unsupported transport",
                "A câmera recusou o transporte RTSP por TCP.",
            ),
            (
                "invalid data found",
                "Fluxo inválido ou codec incompatível.",
            ),
        ] {
            if lower.contains(part) {
                self.fault = Some(reason);
                break;
            }
        }
    }
}
pub(super) fn monitor(mut reader: impl std::io::Read, signals: Arc<Mutex<Signals>>) {
    let mut buf = [0; 4096];
    let mut line = Vec::new();
    while let Ok(n) = reader.read(&mut buf) {
        if n == 0 {
            break;
        }
        for &b in &buf[..n] {
            if b == b'\n' || b == b'\r' {
                if !line.is_empty() {
                    signals
                        .lock()
                        .unwrap()
                        .parse(&String::from_utf8_lossy(&line));
                    line.clear();
                }
            } else if line.len() < 4096 {
                line.push(b);
            }
        }
    }
}
#[derive(Default)]
pub(super) struct Stats {
    pub start: Option<Instant>,
    pub first: Option<Duration>,
    recent: VecDeque<Instant>,
}
impl Stats {
    pub fn begin(&mut self) {
        *self = Self {
            start: Some(Instant::now()),
            ..Default::default()
        };
    }
    pub fn frame(&mut self) {
        let now = Instant::now();
        self.first
            .get_or_insert(now.duration_since(self.start.unwrap_or(now)));
        self.recent.push_back(now);
        while self.recent.len() > 120
            || self
                .recent
                .front()
                .is_some_and(|t| now.duration_since(*t) > Duration::from_secs(3))
        {
            self.recent.pop_front();
        }
    }
    pub fn fps(&self) -> f32 {
        if self.recent.len() < 2 || self.recent.back().unwrap().elapsed() > Duration::from_secs(2) {
            return 0.;
        }
        (self.recent.len() - 1) as f32
            / (self
                .recent
                .back()
                .unwrap()
                .duration_since(*self.recent.front().unwrap())
                .as_secs_f32()
                .max(0.001))
    }
}
impl Preview {
    pub(super) fn codec(&self) -> &'static str {
        if !self.rtsp {
            return if self.profile == 2 { "JPEG" } else { "MJPEG" };
        }
        self.stream
            .as_ref()
            .and_then(|s| s.signals.lock().unwrap().codec)
            .unwrap_or("RTSP")
    }
    pub(super) fn metrics(&self) -> String {
        if self
            .stream
            .as_ref()
            .is_some_and(|s| self.texture.is_some() && s.seen.elapsed() > Duration::from_secs(2))
        {
            return "Sem quadros novos · imagem congelada".into();
        }
        self.measurements()
    }
    pub(super) fn measurements(&self) -> String {
        if let Some(first) = self.stats.first {
            let [w, h] = self.texture.as_ref().map(|t| t.size()).unwrap_or([0, 0]);
            format!(
                "{} · {w}×{h} · {:.1} fps · 1º quadro {} ms",
                self.codec(),
                self.stats.fps(),
                first.as_millis()
            )
        } else {
            format!("{} · Aguardando imagem", self.codec())
        }
    }
}
#[test]
fn logs_reduced_to_labels() {
    let signals = Arc::new(Mutex::new(Signals::default()));
    monitor(&b"Stream #0:0: Video: hevc (Main)\nrtsp://user:secret@localhost: 401 Unauthorized\nStream #0:0: Video: ppm\n"[..],signals.clone());
    let s = signals.lock().unwrap();
    assert_eq!(s.codec, Some("H.265"));
    assert_eq!(
        s.fault,
        Some("Acesso RTSP recusado. Confira a conta de vídeo.")
    );
}
