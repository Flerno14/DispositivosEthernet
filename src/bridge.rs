use serde::Deserialize;
use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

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
        "return_status" => 10,
        "links" => 20,
        "scan" => 300,
        "firmware" | "restore" | "pick_file" | "export_csv" | "vendor_wizard" => 1800,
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
fn sdk_error(e: &std::io::Error) -> String {
    let name = concat!(
        "DispositivosEthernet-SDK32-",
        env!("CARGO_PKG_VERSION"),
        ".exe"
    );
    match e.raw_os_error(){
        Some(5|32|33|225|226|1260)=>format!("Windows impediu o acesso a {name} (código {}). Confira as notificações de segurança e as permissões. Após a liberação, use Verificar componentes. A busca local continua disponível.",e.raw_os_error().unwrap()),
        Some(2|3)=>format!("{name} ausente. Confira a quarentena e extraia os dois executáveis do pacote original na mesma pasta."),
        _=>format!("Não foi possível abrir {name}. {e}"),
    }
}
#[test]
fn worker_errors_are_distinct() {
    for code in [5, 32, 33, 225, 226, 1260] {
        let msg = sdk_error(&std::io::Error::from_raw_os_error(code));
        assert!(msg.contains("segurança") && msg.contains("SDK32") && !msg.contains("ausente"));
    }
    assert!(sdk_error(&std::io::Error::from_raw_os_error(2)).contains("ausente"));
}
impl Engine {
    fn start(sdk: bool) -> Result<Self, String> {
        use std::os::windows::fs::OpenOptionsExt;
        let mut exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let _lock = if sdk {
            let name = concat!(
                "DispositivosEthernet-SDK32-",
                env!("CARGO_PKG_VERSION"),
                ".exe"
            );
            exe.set_file_name(name);
            let file = std::fs::OpenOptions::new()
                .read(true)
                .share_mode(1)
                .open(&exe)
                .map_err(|e| sdk_error(&e))?;
            let hash = super::video::rtsp::digest(&file)
                .map_err(|_| "Falha ao validar o auxiliar SDK.")?;
            if !hash.eq_ignore_ascii_case(include_str!("../Sdk32.sha256").trim()) {
                return Err(
                    "Auxiliar SDK incompatível. Extraia os dois executáveis do mesmo pacote."
                        .into(),
                );
            }
            Some(file)
        } else {
            None
        };
        let mut cmd = Command::new(&exe);
        cmd.arg(if sdk { "--sdk32" } else { "--rede" });
        let mut child = cmd
            .creation_flags(0x08000000)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| {
                if sdk {
                    sdk_error(&e)
                } else {
                    format!("Falha ao iniciar motor x64: {e}")
                }
            })?;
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
    fn run(&mut self, request: &Value) -> Result<Envelope, String> {
        writeln!(self.input, "{request}")
            .and_then(|_| self.input.flush())
            .map_err(|_| {
                "Comunicação interrompida. Resultado desconhecido. Confira antes de repetir."
                    .to_owned()
            })?;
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
    r["op"] == "initialize" || (r["op"] == "scan" && !r["range"].is_null())
}

fn dispatch(worker: &mut Option<Engine>, request: &Value, sdk: bool) -> Result<Value, Failure> {
    if worker.is_none() {
        *worker = Some(Engine::start(sdk).map_err(Failure::rejected)?);
    }
    match worker.as_mut().unwrap().run(request) {
        Ok(e) if e.ok => Ok(e.data.unwrap_or(Value::Null)),
        Ok(e) => Err(e.failure()),
        Err(e) => {
            *worker = None;
            Err(e.into())
        }
    }
}

#[test]
fn sdk_routes() {
    use serde_json::json;
    assert!(needs_sdk(&json!({"op":"initialize"})));
    assert!(needs_sdk(&json!({"op":"scan","range":"a"})));
    for op in ["scan", "video", "apply", "verify_mac", "links", "ntp_apply"] {
        assert!(!needs_sdk(&json!({"op":op})));
    }
}

impl Bridge {
    pub fn new() -> Self {
        let (tx, jobs) = mpsc::channel::<Value>();
        let (done, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut native = None;
            let mut sdk = None;
            for request in jobs {
                let mut result = if needs_sdk(&request) {
                    dispatch(&mut sdk, &request, true)
                } else {
                    dispatch(&mut native, &request, false)
                };
                if request["op"] == "compatibility" {
                    if let Ok(Value::Object(data)) = &mut result {
                        let report = match dispatch(
                            &mut sdk,
                            &serde_json::json!({"op":"compatibility"}),
                            true,
                        ) {
                            Ok(v) if v["bits"] == 32 && v["sdkLoaded"] == true => {
                                serde_json::json!({"ok":true,"state":"32 bits · SDK carregado e funções verificadas"})
                            }
                            Ok(v) if v["bits"] == 32 => {
                                serde_json::json!({"ok":false,"state":"32 bits · SDK indisponível ou incompleto"})
                            }
                            Ok(_) => {
                                serde_json::json!({"ok":false,"state":"Arquitetura inesperada"})
                            }
                            Err(e) => serde_json::json!({"ok":false,"state":e.message}),
                        };
                        data.remove("sdkLoaded");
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
