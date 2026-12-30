use super::*;

pub(super) fn protocol(onvif: bool, cgi: bool, rpc: bool) -> &'static str {
    if onvif {
        "ONVIF"
    } else if cgi {
        "CGI"
    } else if rpc {
        "JSON-RPC"
    } else {
        "SDK Intelbras/Dahua"
    }
}
pub(super) fn select(
    ui: &mut egui::Ui,
    d: &Device,
    onvif: bool,
    cgi: bool,
    rpc: bool,
) -> (bool, bool, bool) {
    let id: String = d
        .model
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    let blocked = id.to_ascii_uppercase().contains("VIP9440DULTRAIAFT");
    let mut choice = protocol(onvif, cgi, rpc);
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(&mut choice, "SDK Intelbras/Dahua", "SDK Intelbras/Dahua");
        ui.selectable_value(&mut choice, "JSON-RPC", "Painel web (JSON-RPC)");
        ui.add_enabled_ui(!blocked, |ui| {
            ui.selectable_value(&mut choice, "CGI", "CGI");
        });
        ui.selectable_value(&mut choice, "ONVIF", "ONVIF");
    });
    if blocked {
        ui.colored_label(NEW_DEVICE,"CGI bloqueado. Este modelo já apresentou reinícios anormais inclusive no IP Utility. Garanta acesso local à alimentação.");
    }
    if choice == "SDK Intelbras/Dahua" {
        caption(ui,"Use a conta da câmera com permissão no SDK. A revisão verifica MAC, série e porta de serviço.");
    }
    (choice == "ONVIF", choice == "CGI", choice == "JSON-RPC")
}

pub(super) const LIMIT: u64 = 600;
const STABLE: u64 = 180;
#[derive(Default)]
pub(super) struct Recovery {
    pub(super) offline: bool,
    pub(super) stable: Option<Instant>,
    previous: Option<bool>,
    pub(super) drops: u32,
    last_ping: Option<bool>,
    ping_losses: u32,
    services: String,
    port: u16,
}
impl Recovery {
    pub(super) fn resumed(offline: bool) -> Self {
        Self {
            offline,
            ..Default::default()
        }
    }
    pub(super) fn request(&self, d: &Device, sn: &str, port: u16) -> Value {
        let service = if self.port > 0 {
            self.port
        } else if port > 0 {
            port
        } else {
            d.detail("port").parse::<u16>().unwrap_or(37777)
        };
        json!({"op":"return_status","mode":"web","previous":d.ip,"url":if batch::valid_url(d,&d.web){&d.web}else{&d.onvif},
          "mac":d.mac,"serial":sn,"restartPort":service,"rtspPort":d.detail("rtspPort").parse::<u16>().unwrap_or(554),
          "checkIdentity":self.offline && self.stable.is_none_or(|s|s.elapsed().as_secs()>=STABLE)})
    }
    pub(super) fn observe(&mut self, v: &Value, now: Instant) -> Result<bool, &'static str> {
        if v["mismatch"] == true {
            return Err("Identidade divergente. Confira o IP e a série.");
        }
        let up = v["online"]
            .as_bool()
            .ok_or("Resposta inválida do monitor.")?;
        if !up {
            self.offline = true;
            if self.previous != Some(false) {
                self.drops += 1;
            }
        }
        self.previous = Some(up);
        if let Some(p) = v["ping"].as_bool() {
            if self.last_ping == Some(true) && !p {
                self.ping_losses += 1;
            }
            self.last_ping = Some(p);
        }
        let rtsp = v["rtsp"] == true;
        let sdk = v["sdk"] == true;
        if let Some(p) = v["port"].as_u64().and_then(|p| u16::try_from(p).ok()) {
            self.port = p;
        }
        let flag = |ok| if ok { "ok" } else { "—" };
        self.services = format!(
            "HTTP {} · RTSP {} · SDK TCP {}",
            flag(up),
            flag(rtsp),
            flag(sdk)
        );
        if !self.offline || !up || !rtsp || !sdk {
            self.stable = None;
            return Ok(false);
        }
        if self.stable.is_none() && v["identity"] == true {
            self.stable = Some(now);
        }
        Ok(self
            .stable
            .is_some_and(|s| now.duration_since(s).as_secs() >= STABLE)
            && v["identity"] == true)
    }
    pub(super) fn repeated(&self) -> bool {
        self.drops > 1 || self.ping_losses > 1
    }
    pub(super) fn summary(&self) -> String {
        let state = if !self.offline {
            "Aguardando queda".into()
        } else if let Some(t) = self.stable {
            format!(
                "Estabilidade {} s · MAC e série conferidos",
                t.elapsed().as_secs()
            )
        } else {
            "Aguardando serviços e identidade".into()
        };
        format!(
            "{} · {}{}",
            state,
            self.services,
            if self.repeated() {
                " · Quedas repetidas, possível reinicialização anormal"
            } else {
                ""
            }
        )
    }
}
pub(super) const CHECKING: &str = "Verificando vídeo ao vivo e gravação recente no cartão…";
pub(super) const MEDIA_OK: &str = "Vídeo e gravação confirmados";
pub(super) const MEDIA_PENDING: &str = "Serviços acessíveis, mídia sem confirmação completa";
pub(super) fn media_request(mut probe: Value, user: String, password: String) -> Value {
    probe["op"] = json!("media_check");
    probe["user"] = json!(user.trim());
    probe["password"] = json!(password);
    probe
}
pub(super) fn storage_note(code: &str) -> Option<&'static str> {
    match code {
        "no_sd" => Some("SDK · nenhum cartão detectado. Confira o encaixe e a compatibilidade."),
        "no_disks" => Some("SDK · nenhum disco listado. Presença do cartão não confirmada."),
        "sd_present" => Some("SDK · cartão detectado. Gravação não confirmada."),
        "sd_unknown" => Some("SDK · cartão listado, estado indisponível."),
        "disks" => Some("SDK · armazenamento listado, tipo e gravação não confirmados."),
        _ => None,
    }
}
pub(super) fn report_media(reply: Reply, ip: &str) -> (bool, String) {
    let Some(data) = reply
        .result
        .ok()
        .filter(|v| reply.op == "media_check" && v["ip"] == ip)
    else {
        return (
            false,
            "Consulta interrompida. Confira a conta do painel e a identidade.".into(),
        );
    };
    let live = data["live"].as_u64().unwrap_or_default();
    let stored = data["playback"].as_u64().unwrap_or_default();
    let video = if live >= 3 {
        format!("Ao vivo · {live} quadros")
    } else {
        "Ao vivo sem confirmação".into()
    };
    let growing = data["card"] == "growing";
    let until = data["until"]
        .as_str()
        .filter(|s| s.len() == 19 && s.bytes().all(|b| b.is_ascii_digit() || b" :-".contains(&b)))
        .unwrap_or("");
    let card = match data["card"].as_str() {
        Some(code) if storage_note(code).is_some() => storage_note(code).unwrap().into(),
        Some("growing" | "short") => format!("Gravação avançou até {until}"),
        Some("error") => "Cartão sem escrita disponível ou em verificação".into(),
        Some("absent") => "Cartão não identificado".into(),
        Some("pending") => {
            "Sem avanço confirmado no intervalo. Confira a agenda ou gravação por evento".into()
        }
        Some("unsupported") => "Consulta de cartão indisponível".into(),
        _ => "Índice de gravações indisponível".into(),
    };
    let playback = if growing && stored >= 3 {
        format!("Reprodução · {stored} quadros")
    } else if growing {
        "Reprodução sem confirmação".into()
    } else {
        "Reprodução não testada".into()
    };
    let ok = live >= 3
        && stored >= 3
        && growing
        && !until.is_empty()
        && data["decoderUnavailable"] != true;
    (ok, format!("{video} · {card} · {playback}"))
}
pub(super) struct Watch {
    login: Option<(String, String)>,
    media_pending: bool,
    probe: Value,
    serial: String,
    mac: String,
    started: Instant,
    next: Instant,
    waiting: bool,
    method: &'static str,
    recovery: Recovery,
}
impl App {
    pub(super) fn watch_restart(&mut self, serial: String, login: Option<(String, String)>) {
        let Some(d) = self.chosen.and_then(|i| self.devices.get(i)) else {
            return;
        };
        let link = self.connection();
        let now = Instant::now();
        let recovery = Recovery::default();
        let mut probe = recovery.request(d, &serial, self.maintenance.restart_port);
        probe["adapter"] = json!(link.id);
        probe["local"] = json!(link.ip);
        self.restart = Some(Watch {
            login,
            media_pending: false,
            probe,
            serial,
            mac: d.mac.clone(),
            started: now,
            next: now,
            waiting: false,
            method: self.maintenance.restart_method(),
            recovery,
        });
        self.busy = "watch_restart".into();
    }
    fn finish_watch(&mut self, ok: bool, note: &str) {
        let Some(w) = self.restart.take() else { return };
        self.busy.clear();
        self.error = !ok;
        let ip = w.probe["previous"].as_str().unwrap_or_default();
        let text = format!(
            "{} · {} s · {note} · {}",
            w.method,
            w.started.elapsed().as_secs(),
            w.recovery.summary()
        );
        self.status = format!("{ip} · {text}");
        self.activity.record_classified(
            "return_status",
            ip.into(),
            &text,
            &w.mac,
            &w.serial,
            !ok || w.recovery.repeated(),
        );
    }
    #[cfg(test)]
    pub(super) fn simulate_stable_return(&mut self) {
        let w = self.restart.as_mut().unwrap();
        w.recovery.offline = true;
        w.recovery.stable = Some(Instant::now() - Duration::from_secs(STABLE + 1));
        w.next = Instant::now();
        self.poll_restart();
    }
    pub(super) fn poll_restart(&mut self) {
        let Some(w) = self.restart.as_mut() else {
            return;
        };
        if w.waiting {
            return;
        }
        let seconds = w.started.elapsed().as_secs();
        if seconds >= LIMIT {
            self.finish_watch(
                false,
                "Retorno não confirmado em 10 min. Não repita o pedido.",
            );
            return;
        }
        self.status = format!("{} · {seconds}/600 s · {}", w.method, w.recovery.summary());
        if Instant::now() >= w.next {
            w.probe["checkIdentity"] = json!(
                w.recovery.offline
                    && w.recovery
                        .stable
                        .is_none_or(|s| s.elapsed().as_secs() >= STABLE)
            );
            if w.recovery.port > 0 {
                w.probe["restartPort"] = json!(w.recovery.port);
            }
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
        if w.media_pending {
            let (ok, msg) = report_media(reply, w.probe["previous"].as_str().unwrap_or_default());
            self.finish_watch(
                ok,
                &format!("{} · {msg}", if ok { MEDIA_OK } else { MEDIA_PENDING }),
            );
            return;
        }
        w.waiting = false;
        if w.started.elapsed().as_secs() >= LIMIT {
            self.poll_restart();
            return;
        }
        let Some(v) = reply.result.ok().filter(|v| v["ip"] == w.probe["previous"]) else {
            self.finish_watch(false, "Consulta interrompida. Retorno não confirmado.");
            return;
        };
        match w.recovery.observe(&v, Instant::now()) {
            Ok(true) => {
                let Some((user, password)) = w.login.take() else {
                    self.finish_watch(false,"Serviços confirmados. A conta ONVIF não foi usada no painel. Verifique vídeo e cartão.");
                    return;
                };
                w.waiting = true;
                w.media_pending = true;
                self.status = CHECKING.into();
                if self
                    .bridge
                    .tx
                    .send(media_request(w.probe.clone(), user, password))
                    .is_err()
                {
                    self.finish_watch(false, MEDIA_PENDING);
                }
            }
            Ok(false) => w.next = Instant::now() + Duration::from_secs(4),
            Err(e) => self.finish_watch(false, e),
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
fn recovery_needs_drop_services_identity_and_full_window() {
    let mut r = Recovery::default();
    let start = Instant::now();
    let mut sample = json!({"online":true,"rtsp":true,"sdk":true,"identity":true});
    assert_eq!(r.observe(&sample, start), Ok(false));
    for (t, online) in [
        (1, false),
        (60, true),
        (125, false),
        (209, true),
        (388, true),
    ] {
        sample["online"] = json!(online);
        assert_eq!(
            r.observe(&sample, start + Duration::from_secs(t)),
            Ok(false)
        );
    }
    assert!(r.repeated());
    sample["identity"] = json!(false);
    assert_eq!(
        r.observe(&sample, start + Duration::from_secs(389)),
        Ok(false)
    );
    sample["identity"] = json!(true);
    assert_eq!(
        r.observe(&sample, start + Duration::from_secs(390)),
        Ok(true)
    );
    for key in ["rtsp", "sdk"] {
        sample[key] = json!(false);
        assert_eq!(
            r.observe(&sample, start + Duration::from_secs(391)),
            Ok(false)
        );
        assert!(r.stable.is_none());
        sample[key] = json!(true);
    }
    sample["mismatch"] = json!(true);
    assert!(r.observe(&sample, start).is_err());
}

#[test]
fn complete_media_needs_both_decoders_and_new_recording() {
    for (live, playback, card, expected) in [
        (30, 30, "growing", true),
        (0, 30, "growing", false),
        (20, 0, "growing", false),
        (40, 20, "pending", false),
        (20, 0, "absent", false),
    ] {
        let result = report_media(
            Reply {
                op: "media_check".into(),
                result: Ok(
                    json!({"ip":"192.0.2.8","live":live,"playback":playback,"card":card,"until":"2026-12-22 12:55:01"}),
                ),
            },
            "192.0.2.8",
        );
        assert_eq!(result.0, expected);
    }
}
