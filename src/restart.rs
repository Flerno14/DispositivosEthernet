use super::*;

pub(super) fn protocol(onvif: bool, cgi: bool) -> &'static str {
    if onvif {
        "ONVIF"
    } else if cgi {
        "CGI"
    } else {
        "JSON-RPC"
    }
}

pub(super) fn select(ui: &mut egui::Ui, d: &Device, onvif: bool, cgi: bool) -> (bool, bool) {
    let model: String = d
        .model
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    let affected = model.to_ascii_uppercase().contains("VIP9440DULTRAIAFT");
    let mut selected = protocol(onvif, cgi);
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(&mut selected, "JSON-RPC", "Painel web (JSON-RPC)");
        ui.add_enabled_ui(!affected, |ui| {
            ui.selectable_value(&mut selected, "CGI", "CGI");
        });
        ui.selectable_value(&mut selected, "ONVIF", "ONVIF");
    });
    if affected {
        ui.colored_label(NEW_DEVICE,"CGI bloqueado neste modelo. JSON-RPC ainda sem validação física. Use uma janela de manutenção com acesso local.");
    }
    (selected == "ONVIF", selected == "CGI")
}

pub(super) struct Watch {
    probe: Value,
    serial: String,
    mac: String,
    started: Instant,
    next: Instant,
    offline: bool,
    consecutive: u8,
    waiting: bool,
}
impl Watch {
    fn observed(&mut self, online: bool) -> bool {
        if !online {
            self.offline = true;
            self.consecutive = 0;
        } else if self.offline {
            self.consecutive += 1;
        }
        self.consecutive >= 3
    }
}
impl App {
    pub(super) fn watch_restart(&mut self, serial: String) {
        let Some(d) = self.chosen.and_then(|i| self.devices.get(i)) else {
            return;
        };
        let link = self.connection();
        let now = Instant::now();
        self.restart = Some(Watch {
            probe: json!({"op":"return_status","mode":"web","previous":d.ip,"url":if batch::valid_url(d,&d.web){&d.web}else{&d.onvif},"adapter":link.id,"local":link.ip}),
            serial,
            mac: d.mac.clone(),
            started: now,
            next: now,
            offline: false,
            consecutive: 0,
            waiting: false,
        });
        self.busy = "watch_restart".into();
    }
    fn finish_watch(&mut self, ok: bool, note: &str) {
        let Some(w) = self.restart.take() else { return };
        self.busy.clear();
        self.error = !ok;
        let ip = w.probe["previous"].as_str().unwrap_or_default();
        let text = format!("{} s · {note}", w.started.elapsed().as_secs());
        self.status = format!("{ip} · {text}");
        self.activity
            .record_classified("return_status", ip.into(), &text, &w.mac, &w.serial, !ok);
    }
    pub(super) fn poll_restart(&mut self) {
        let Some(w) = self.restart.as_mut() else {
            return;
        };
        if w.waiting {
            return;
        }
        let seconds = w.started.elapsed().as_secs();
        if seconds >= 180 {
            let note = if w.offline {
                "Painel não voltou de forma estável. Confira a alimentação e o vídeo antes de repetir."
            } else {
                "Queda não observada. Reinício não confirmado. Confira a câmera antes de repetir."
            };
            self.finish_watch(false, note);
            return;
        }
        self.status = format!(
            "{} · {seconds}/180 s · {}",
            w.probe["previous"].as_str().unwrap_or_default(),
            if w.offline {
                "Aguardando três respostas seguidas do painel…"
            } else {
                "Aguardando queda do painel. Não repita o comando…"
            }
        );
        if Instant::now() >= w.next {
            w.waiting = true;
            if self.bridge.tx.send(w.probe.clone()).is_err() {
                self.finish_watch(false, "Monitoramento indisponível.");
            }
        }
    }
    pub(super) fn restart_reply(&mut self, reply: Reply) {
        let Some(w) = self.restart.as_mut() else {
            return;
        };
        w.waiting = false;
        let online = reply
            .result
            .ok()
            .filter(|v| v["ip"] == w.probe["previous"])
            .and_then(|v| v["online"].as_bool());
        if w.started.elapsed().as_secs() >= 180 {
            self.poll_restart();
            return;
        }
        if let Some(up) = online {
            w.next = Instant::now() + Duration::from_secs(3);
            if w.observed(up) {
                self.finish_watch(true, "Painel voltou a responder. Verifique o vídeo.");
            }
        } else {
            self.finish_watch(
                false,
                "Consulta interrompida. Confira a conexão com a câmera.",
            );
        }
    }
    pub(super) fn stop_watch_ui(&mut self, ui: &mut egui::Ui) {
        if self.restart.as_ref().is_some_and(|w| !w.waiting)
            && ui.button("Encerrar espera").clicked()
        {
            self.finish_watch(false, "Espera encerrada. Retorno não confirmado.");
        }
    }
}
#[test]
fn individual_restart_requires_drop_then_stable_panel() {
    let now = Instant::now();
    let mut w = Watch {
        probe: Value::Null,
        serial: String::new(),
        mac: String::new(),
        started: now,
        next: now,
        offline: false,
        consecutive: 0,
        waiting: false,
    };
    for up in [true, true, true, false, true, true, false, true, true] {
        assert!(!w.observed(up));
    }
    assert!(w.observed(true));
}
