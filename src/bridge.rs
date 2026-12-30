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
    r["op"] == "compatibility" || r["op"] == "initialize" || r["op"] == "scan"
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
    assert!(needs_sdk(&json!({"op":"compatibility"})));
    assert!(needs_sdk(&json!({"op":"scan","range":"a"})));
    assert!(needs_sdk(&json!({"op":"scan"})));
    for op in ["video", "apply", "verify_mac", "links", "ntp_apply"] {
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
                // A scan is read-only. Never retry writes or use an unverified SDK.
                if request["op"] == "scan" && result.is_err() && sdk.is_none() {
                    let failure = &result.as_ref().unwrap_err().message;
                    if let Ok(mut partial) = dispatch(&mut native, &request, false) {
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
