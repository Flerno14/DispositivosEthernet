use serde::Deserialize;
use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::time::{Duration, Instant};

#[derive(Default, Clone, Deserialize)]
pub struct Progress {
    pub progress: String,
    pub done: usize,
    pub total: usize,
}
impl Progress {
    pub fn label(&self) -> &'static str {
        match self.progress.as_str() {
            "combined" => "Buscando na rede local e nas faixas",
            "local" => "Buscando na rede local",
            "routes" => "Verificando rotas",
            "range" if self.total > 0 => "Testando respostas ICMP",
            "models" | "range" => "Aguardando identificação dos dispositivos",
            "sdk" => "Consultando modelos pelo SDK",
            "merge" => "Conferindo MACs e resultados",
            "fallback" => "Repetindo sem o SDK",
            _ => "Preparando busca",
        }
    }
}
#[derive(Default, Clone)]
pub struct ScanControl {
    cancel: Arc<AtomicBool>,
    current: Arc<Mutex<Progress>>,
}
impl ScanControl {
    pub fn begin(&self) {
        self.cancel.store(false, Ordering::Release);
        self.set(Progress::default());
    }
    pub fn stop(&self) {
        self.cancel.store(true, Ordering::Release);
    }
    pub fn stopped(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }
    pub fn progress(&self) -> Progress {
        self.current.lock().unwrap().clone()
    }
    fn set(&self, p: Progress) {
        *self.current.lock().unwrap() = p;
    }
    fn wait(&self, rx: &Receiver<String>, limit: Duration) -> Result<Envelope, String> {
        let start = Instant::now();
        loop {
            if self.stopped() {
                return Err("Busca cancelada.".into());
            }
            let remaining = limit.saturating_sub(start.elapsed());
            if remaining.is_zero() {
                return Err("Tempo esgotado na busca.".into());
            }
            let line = match rx.recv_timeout(remaining.min(Duration::from_millis(50))) {
                Ok(l) => l,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => return Err("Componente de busca encerrado.".into()),
            };
            if let Ok(p) = serde_json::from_str::<Progress>(&line) {
                if p.done <= p.total {
                    self.set(p);
                }
                continue;
            }
            return serde_json::from_str(&line)
                .map_err(|e| format!("Resposta de busca inválida: {e}"));
        }
    }
}

#[derive(Deserialize)]
struct Envelope {
    ok: bool,
    data: Option<Value>,
    error: Option<String>,
    phase: Option<String>,
    mac: Option<String>,
}
#[derive(Debug)]
pub struct Failure {
    pub message: String,
    pub before_send: bool,
    pub mac: Option<String>,
}
impl Failure {
    pub fn rejected(message: String) -> Self {
        Self {
            message,
            before_send: true,
            mac: None,
        }
    }
}
impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self {
            message,
            before_send: false,
            mac: None,
        }
    }
}
impl From<&str> for Failure {
    fn from(message: &str) -> Self {
        message.to_owned().into()
    }
}
impl Envelope {
    fn failure(self) -> Failure {
        Failure {
            message: self.error.unwrap_or_else(|| "Operação recusada.".into()),
            before_send: self.phase.as_deref() == Some("before_send"),
            mac: self.mac,
        }
    }
}

pub struct Reply {
    pub op: String,
    pub result: Result<Value, Failure>,
}
pub struct Bridge {
    pub tx: Sender<Value>,
    pub rx: Receiver<Reply>,
}

struct Engine {
    child: Child,
    input: ChildStdin,
    output: Receiver<String>,
}
fn deadline(op: &str) -> Duration {
    Duration::from_secs(match op {
        "connectivity" | "return_status" => 22,
        "links" => 20,
        "scan" => 300,
        "camera_backup" => 120,
        "check_backup" | "firmware" | "restore" | "pick_file" | "export_csv" | "vendor_wizard" => {
            1800
        }
        _ => 90,
    })
}
fn response(output: &Receiver<String>, limit: Duration) -> Result<Envelope, String> {
    let line = output.recv_timeout(limit).map_err(|err| {
        match err {
            mpsc::RecvTimeoutError::Timeout => {
                "Tempo esgotado. Resultado desconhecido. Confira o equipamento antes de repetir."
            }
            mpsc::RecvTimeoutError::Disconnected => {
                "Componente de rede encerrado. Resultado desconhecido. Confira antes de repetir."
            }
        }
        .to_owned()
    })?;
    serde_json::from_str(&line).map_err(|e| format!("Resposta do componente de rede inválida: {e}"))
}
fn engine_error(e: &std::io::Error) -> String {
    if matches!(e.raw_os_error(), Some(5 | 32 | 33 | 225 | 226 | 1260)) {
        format!("Windows impediu o acesso ao motor de {} bits. Confira as notificações de segurança e as permissões. {e}",usize::BITS)
    } else {
        format!("Falha ao iniciar o motor de {} bits. {e}", usize::BITS)
    }
}
#[test]
fn engine_permission_errors() {
    assert!(engine_error(&std::io::Error::from_raw_os_error(5)).contains("segurança"));
}
impl Engine {
    fn start(sdk: bool) -> Result<Self, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut child = Command::new(exe)
            .arg("--rede")
            .args(sdk.then_some("--sdk"))
            .creation_flags(0x08000000)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| engine_error(&e))?;
        let input = child.stdin.take().unwrap();
        let stream = BufReader::new(child.stdout.take().unwrap());
        let (send, output) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            for line in stream.lines().map_while(Result::ok) {
                if send.send(line).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            input,
            output,
        })
    }
    fn run(&mut self, request: &Value, scan: Option<&ScanControl>) -> Result<Envelope, String> {
        writeln!(self.input, "{request}")
            .and_then(|_| self.input.flush())
            .map_err(|_| {
                "Comunicação interrompida. Resultado desconhecido. Confira antes de repetir."
                    .to_owned()
            })?;
        if let Some(control) = scan {
            return control.wait(&self.output, deadline("scan"));
        }
        response(&self.output, deadline(request["op"].as_str().unwrap_or("")))
    }
}
impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
#[cfg(test)]
#[test]
fn timeout_and_disconnection_are_explicit() {
    let (tx, rx) = mpsc::channel();
    assert!(response(&rx, Duration::ZERO)
        .err()
        .unwrap()
        .contains("Tempo esgotado"));
    drop(tx);
    assert!(response(&rx, Duration::ZERO)
        .err()
        .unwrap()
        .contains("encerrado"));
    let (tx, rx) = mpsc::channel();
    tx.send(r#"{"ok":true,"data":1}"#.into()).unwrap();
    assert!(response(&rx, Duration::from_secs(1)).unwrap().ok);
}
#[cfg(test)]
#[test]
fn structured_phase_only() {
    for phase in ["sending", "readback", "before_send", "other", ""] {
        for msg in ["Tempo esgotado", "The operation has timed out.", "拒绝"] {
            let e: Envelope =
                serde_json::from_value(serde_json::json!({"ok":false,"phase":phase,"error":msg}))
                    .unwrap();
            assert_eq!(e.failure().before_send, phase == "before_send");
        }
    }
    assert!(
        !serde_json::from_str::<Envelope>(r#"{"ok":false}"#)
            .unwrap()
            .failure()
            .before_send
    );
}
fn needs_sdk(r: &Value) -> bool {
    r["sdkRestart"] == true
        || r["sdkNetwork"] == true
        || (r["op"] == "storage_health" && r["storageSdk"] == true)
        || r["op"] == "media_check"
        || r["op"] == "return_status"
        || (r["op"] == "camera_backup" && r["sdkBackup"] == true)
        || r["op"] == "compatibility"
        || r["op"] == "initialize"
        || r["op"] == "scan"
}

fn dispatch(
    worker: &mut Option<Engine>,
    request: &Value,
    sdk: bool,
    scan: Option<&ScanControl>,
) -> Result<Value, Failure> {
    if scan.is_some_and(ScanControl::stopped) {
        return Err(Failure::rejected("Busca cancelada.".into()));
    }
    if worker.is_none() {
        *worker = Some(Engine::start(sdk).map_err(Failure::rejected)?);
    }
    match worker.as_mut().unwrap().run(request, scan) {
        Ok(e) if e.ok => Ok(e.data.unwrap_or(Value::Null)),
        Ok(e) => Err(e.failure()),
        Err(e) => {
            *worker = None;
            Err(e.into())
        }
    }
}

#[test]
fn scan_progress_and_cancel() {
    let control = ScanControl::default();
    let (tx, rx) = mpsc::channel();
    tx.send(r#"{"progress":"range","done":8,"total":16}"#.into())
        .unwrap();
    tx.send(r#"{"ok":true,"data":5}"#.into()).unwrap();
    assert!(control.wait(&rx, Duration::from_secs(1)).unwrap().ok);
    assert_eq!(control.progress().done, 8);
    control.stop();
    assert!(control
        .wait(&rx, Duration::from_secs(1))
        .err()
        .unwrap()
        .contains("cancelada"));
    control.begin();
    assert!(!control.stopped() && control.progress().total == 0);
}
#[test]
fn stopping_while_waiting_does_not_need_a_network_reply() {
    let control = ScanControl::default();
    let other = control.clone();
    let (tx, rx) = mpsc::channel();
    let worker = std::thread::spawn(move || other.wait(&rx, Duration::from_secs(5)));
    tx.send(r#"{"progress":"local","done":0,"total":0}"#.into())
        .unwrap();
    let since = Instant::now();
    while control.progress().progress != "local" && since.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(control.progress().progress, "local");
    control.stop();
    assert_eq!(
        worker.join().unwrap().err().as_deref(),
        Some("Busca cancelada.")
    );
    drop(tx);
}
#[test]
fn sdk_routes() {
    assert!(needs_sdk(&json!({"op":"return_status"})));
    for op in ["reboot", "maintenance_identity"] {
        assert!(needs_sdk(&json!({"op":op,"sdkRestart":true})));
        assert!(!needs_sdk(&json!({"op":op,"rpcRestart":true})));
    }
    use serde_json::json;
    assert!(needs_sdk(&json!({"op":"initialize"})));
    assert!(needs_sdk(&json!({"op":"media_check"})));
    for op in ["ports", "apply"] {
        assert!(needs_sdk(&json!({"op":op,"sdkNetwork":true})));
        assert!(!needs_sdk(&json!({"op":op,"sdkNetwork":false})));
    }
    assert!(needs_sdk(&json!({"op":"camera_backup","sdkBackup":true})));
    assert!(!needs_sdk(&json!({"op":"camera_backup","sdkBackup":false})));
    assert!(needs_sdk(&json!({"op":"compatibility"})));
    assert!(needs_sdk(&json!({"op":"scan","range":"a"})));
    assert!(needs_sdk(&json!({"op":"scan"})));
    for op in ["video", "apply", "verify_mac", "links", "ntp_apply"] {
        assert!(!needs_sdk(&json!({"op":op})));
    }
}

impl Bridge {
    pub fn new(control: ScanControl) -> Self {
        let (tx, jobs) = mpsc::channel::<Value>();
        let (done, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut native = None;
            let mut sdk = None;
            for mut request in jobs {
                let scan = (request["op"] == "scan").then_some(&control);
                if scan.is_some() {
                    request["progress"] = true.into();
                }
                let mut result = if needs_sdk(&request) {
                    dispatch(&mut sdk, &request, true, scan)
                } else {
                    dispatch(&mut native, &request, false, scan)
                };
                if request["op"] == "media_check" {
                    if let Ok(data) = &mut result {
                        if super::video::rtsp::verify_media(&request, data).is_none() {
                            data["decoderUnavailable"] = true.into();
                        }
                    }
                }
                // A scan is read-only. Never retry writes or use an unverified SDK.
                if request["op"] == "scan" && result.is_err() && sdk.is_none() && !control.stopped()
                {
                    control.set(Progress {
                        progress: "fallback".into(),
                        ..Default::default()
                    });
                    let failure = &result.as_ref().unwrap_err().message;
                    if let Ok(mut partial) = dispatch(&mut native, &request, false, scan) {
                        if let Some(warnings) = partial["warnings"].as_array_mut() {
                            warnings.push(Value::String(format!("Busca sem SDK. {failure}")));
                        }
                        result = Ok(partial);
                    }
                }
                if request["op"] == "compatibility" {
                    if let Ok(Value::Object(data)) = &mut result {
                        let loaded = data.get("sdkLoaded") == Some(&Value::Bool(true));
                        let state = if loaded {
                            "Carregado e verificado"
                        } else {
                            "Indisponível · buscas local e por faixa com cobertura parcial"
                        };
                        let report = serde_json::json!({"ok":loaded,"state":state});
                        data.insert("sdkHost".into(), report);
                        data.insert("uiBits".into(), usize::BITS.into());
                        data.insert(
                            "ffmpeg".into(),
                            Value::String(super::video::rtsp::diagnosis()),
                        );
                    }
                }
                let op = request["op"].as_str().unwrap_or_default().into();
                if done.send(Reply { op, result }).is_err() {
                    break;
                }
            }
        });
        Self { tx, rx }
    }
}
