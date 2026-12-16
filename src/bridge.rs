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
impl Engine {
    fn start() -> Result<Self, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut child = Command::new(exe)
            .arg("--rede")
            .creation_flags(0x08000000)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Falha ao iniciar Rede.exe: {e}"))?;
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
impl Bridge {
    pub fn new() -> Self {
        let (tx, jobs) = mpsc::channel::<Value>();
        let (done, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut engine: Option<Engine> = None;
            for request in jobs {
                let result = (|| {
                    if engine.is_none() {
                        engine = Some(Engine::start().map_err(Failure::rejected)?);
                    }
                    match engine.as_mut().unwrap().run(&request) {
                        Ok(e) if e.ok => {
                            let mut data = e.data.unwrap_or(Value::Null);
                            if request["op"] == "compatibility" && data.is_object() {
                                data["ffmpeg"] = Value::String(super::video::rtsp::diagnosis());
                            }
                            Ok(data)
                        }
                        Ok(e) => Err(e.failure()),
                        Err(e) => {
                            engine = None;
                            Err(e.into())
                        }
                    }
                })();
                let op = request["op"].as_str().unwrap_or_default().into();
                if done.send(Reply { op, result }).is_err() {
                    break;
                }
            }
        });
        Self { tx, rx }
    }
}
