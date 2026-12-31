use super::*;

#[derive(Default)]
pub(super) struct Form {
    action: usize,
    pub(super) allow_http: bool,
    pub(super) sdk_backup: bool,
    pub(super) receipt: Value,
    picked: bool,
    browse: bool,
    pub user: String,
    pub password: String,
    pub(super) repeat: String,
    pub email: String,
    pub file: String,
    pub(super) reviewed: Value,
    pub(super) check_return: bool,
    pub(super) review: bool,
    pub(super) identity: String,
    pub(super) serial: String,
    onvif: bool,
    pub(super) legacy_cgi: bool,
    pub(super) rpc: bool,
    pub(super) restart_port: u16,
    pub(super) ntp_active: bool,
    pub(super) disable_ntp: bool,
    pub(super) original: Value,
    enabled: bool,
    server: String,
    port: String,
    minutes: String,
    confirm_ntp: bool,
}

impl Form {
    pub(super) fn restart_method(&self) -> &'static str {
        restart::protocol(self.onvif, self.legacy_cgi, self.rpc)
    }
    pub(super) fn view(&self) -> (usize, bool, bool) {
        (self.action, self.picked, self.review)
    }
    pub(super) fn is_menu(&self, init: &str) -> bool {
        !self.picked && !self.review && self.action == 0 && (init != "new" || self.browse)
    }
    fn selected(action: usize) -> Self {
        Self {
            action,
            picked: true,
            ..Default::default()
        }
    }
    fn ready_for_review(&self, d: &Device) -> bool {
        if d.blocked() || self.review || self.is_menu(d.detail("initialization")) {
            return false;
        }
        if self.action == 0 {
            return d.detail("initialization") != "ready"
                && !d.mac.is_empty()
                && !self.password.is_empty()
                && self.password == self.repeat;
        }
        if self.action == 6
            && (d.detail("initialization") == "new"
                || self.endpoint(d).is_empty()
                || (!self.endpoint(d).starts_with("https://") && !self.allow_http))
        {
            return false;
        }
        !self.user.trim().is_empty()
            && !self.password.is_empty()
            && (!self.needs_file() || !self.file.trim().is_empty())
    }
    pub(super) fn endpoint<'a>(&self, d: &'a Device) -> &'a str {
        if self.web() {
            &d.web
        } else {
            &d.onvif
        }
    }
    pub(super) fn backup_method(&self) -> &'static str {
        if self.sdk_backup {
            "SDK"
        } else if self.web() {
            "CGI"
        } else {
            "ONVIF"
        }
    }
    pub(super) fn service_port(&self, d: &Device) -> u16 {
        if self.sdk_backup {
            d.detail("port")
                .parse::<u16>()
                .ok()
                .filter(|p| *p > 0)
                .unwrap_or(37777)
        } else {
            0
        }
    }
    fn next_label(&self) -> &'static str {
        if self.action == 6 {
            "Revisar backup"
        } else if self.action == 5 {
            "Consultar NTP"
        } else {
            "Revisar operação"
        }
    }
    pub(super) fn needs_file(&self) -> bool {
        matches!(self.action, 1 | 2)
    }
    pub(super) fn file_op(&self) -> &'static str {
        if self.action == 1 {
            "restore"
        } else {
            "firmware"
        }
    }
    pub(super) fn web(&self) -> bool {
        self.action == 5 || (matches!(self.action, 3 | 4 | 6) && !self.onvif)
    }
    pub(super) fn load_ntp(&mut self, v: &Value) -> Result<(), String> {
        self.enabled = v["enabled"].as_bool().ok_or("Modo NTP ausente.")?;
        self.server = v["server"].as_str().ok_or("Servidor NTP ausente.")?.into();
        self.port = v["port"].as_u64().ok_or("Porta NTP ausente.")?.to_string();
        self.minutes = v["minutes"]
            .as_u64()
            .ok_or("Intervalo NTP ausente.")?
            .to_string();
        self.original = v.clone();
        self.confirm_ntp = false;
        Ok(())
    }
    pub(super) fn proposal(&self) -> Option<Value> {
        let server = self.server.trim();
        let port = self.port.trim().parse::<u16>().ok()?;
        let minutes = self.minutes.trim().parse::<u16>().ok()?;
        if port == 0
            || minutes == 0
            || server.len() > 253
            || server.split('.').any(|s| {
                s.is_empty()
                    || s.len() > 63
                    || s.starts_with('-')
                    || s.ends_with('-')
                    || !s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
            || (server.bytes().all(|b| b.is_ascii_digit() || b == b'.')
                && server.parse::<std::net::Ipv4Addr>().is_err())
        {
            return None;
        }
        Some(json!({"enabled":self.enabled,"server":server,"port":port,"minutes":minutes}))
    }
    fn editor(&mut self, ui: &mut egui::Ui) -> bool {
        let summary = |v: &Value| {
            format!(
                "{} · {}:{} · {} min",
                if v["enabled"] == true {
                    "Ativo"
                } else {
                    "Inativo"
                },
                v["server"].as_str().unwrap_or(""),
                v["port"],
                v["minutes"]
            )
        };
        ui.label(format!("Atual · {}", summary(&self.original)));
        if self.confirm_ntp {
            if let Some(next) = self.proposal() {
                ui.strong(format!("Proposto · {}", summary(&next)));
                if !self.enabled {
                    ui.colored_label(NEW_DEVICE, "O sincronismo automático ficará desativado.");
                }
                if ui.button("Editar parâmetros").clicked() {
                    self.confirm_ntp = false;
                }
                return primary(ui, "Confirmar alteração do NTP", self.confirm_ntp);
            }
        }
        ui.checkbox(&mut self.enabled, "Sincronizar automaticamente por NTP");
        caption(ui, "Servidor NTP · IPv4 ou nome DNS");
        ui.add(
            egui::TextEdit::singleline(&mut self.server)
                .desired_width(f32::INFINITY)
                .margin(egui::Margin::symmetric(8, 7)),
        );
        ui.horizontal_wrapped(|ui| {
            for (label, v) in [
                ("Porta", &mut self.port),
                ("Intervalo em minutos", &mut self.minutes),
            ] {
                ui.vertical(|ui| {
                    caption(ui, label);
                    ui.add(egui::TextEdit::singleline(v).desired_width(135.));
                });
            }
        });
        let next = self.proposal();
        if next.is_none() {
            ui.colored_label(
                NEW_DEVICE,
                "Informe um servidor válido, porta e intervalo de 1 a 65535.",
            );
        }
        caption(
            ui,
            "O fuso horário permanece inalterado. A câmera precisa alcançar o servidor escolhido.",
        );
        if primary(
            ui,
            "Revisar alterações",
            next.is_some_and(|v| v != self.original),
        ) {
            self.confirm_ntp = true;
        }
        false
    }
}

const LABELS: [&str; 7] = [
    "Inicializar câmera",
    "Restaurar backup",
    "Atualizar firmware",
    "Sincronizar hora",
    "Reiniciar câmera",
    "Gerenciar NTP",
    "Criar backup",
];
fn operation_menu(ui: &mut egui::Ui, init: &str) -> Option<usize> {
    let mut chosen = None;
    ui.separator();
    let short = ui.ctx().screen_rect().height() < 550.;
    if !short {
        caption(
            ui,
            "Para restaurar ou atualizar, confirme o suporte ONVIF do modelo e use um arquivo compatível com a revisão de hardware.",
        );
    }
    for (title, actions) in [
        ("Configuração", [0, 1]),
        ("Data e hora", [3, 5]),
        ("Sistema", [2, 4]),
    ] {
        ui.strong(title);
        ui.columns(2, |cols| {
            for (col, action) in cols.iter_mut().zip(actions) {
                let ready = action == 0 && init == "ready";
                let name = if ready {
                    "Já inicializada"
                } else {
                    LABELS[action]
                };
                let name = match action {
                    0 if !ready => format!("{name} · SDK"),
                    1 | 2 => format!("{name} · ONVIF"),
                    3 => format!("{name} · CGI ou ONVIF"),
                    4 => format!("{name} · SDK, JSON-RPC, CGI ou ONVIF"),
                    5 => format!("{name} · CGI"),
                    _ => name.to_string(),
                };
                col.add_enabled_ui(!ready, |ui| {
                    let b = egui::Button::new(name).min_size(egui::vec2(
                        ui.available_width(),
                        if short { 32. } else { 38. },
                    ));
                    if ui
                        .add(b)
                        .on_disabled_hover_text("Se a câmera foi restaurada, atualize a busca.")
                        .clicked()
                    {
                        chosen = Some(action);
                    }
                });
            }
        });
    }
    if ui
        .add_sized(
            [ui.available_width(), 32.],
            egui::Button::new("Criar backup da câmera · CGI, SDK ou ONVIF"),
        )
        .clicked()
    {
        chosen = Some(6);
    }
    chosen
}

const OPS: [&str; 7] = [
    "initialize",
    "restore",
    "firmware",
    "sync_clock",
    "reboot",
    "ntp_apply",
    "camera_backup",
];

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn review_requires_complete_and_unblocked_inputs() {
        let mut d:Device=serde_json::from_value(json!({"ip":"192.0.2.1","mac":"02-00-00-00-00-01","source":"SDK","onvif":"","web":"","info":{},"model":"M","outside":false})).unwrap();
        let mut form = Form::selected(2);
        form.user = "test".into();
        form.password = "sample".into();
        assert!(!form.ready_for_review(&d));
        form.file = "update.bin".into();
        assert!(form.ready_for_review(&d));
        d.info.insert("conflict".into(), "true".into());
        assert!(!form.ready_for_review(&d));
        d.info.clear();
        form.action = 0;
        assert!(!form.ready_for_review(&d));
        form.repeat = form.password.clone();
        assert!(form.ready_for_review(&d));
        form.review = true;
        assert!(!form.ready_for_review(&d));
    }
    #[test]
    fn sdk_restart_is_default_and_never_selected_for_cgi_or_onvif() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut a = App::with_bridge(Bridge {
            tx,
            rx: std::sync::mpsc::channel().1,
        });
        a.devices=serde_json::from_value(json!([{"ip":"192.0.2.3","mac":"02-00-00-00-00-03","source":"SDK","onvif":"http://192.0.2.3/onvif","web":"http://192.0.2.3","info":{"serial":"S"},"model":"M","outside":false}])).unwrap();
        a.select_device(0);
        for (onvif, legacy, rpc) in [
            (false, false, false),
            (false, false, true),
            (false, true, false),
            (true, false, false),
        ] {
            a.maintenance = Form::selected(4);
            a.maintenance.onvif = onvif;
            a.maintenance.legacy_cgi = legacy;
            a.maintenance.rpc = rpc;
            a.maintenance.user = "tester".into();
            a.maintenance.password = "mock".into();
            a.request("maintenance_identity");
            let r = rx.try_recv().unwrap();
            assert_eq!(r["sdkRestart"] == true, !onvif && !legacy && !rpc);
            assert_eq!(r["rebootReview"], true);
            assert_eq!(r["rpcRestart"] == true, rpc);
            a.receive(Reply {
                op: "maintenance_identity".into(),
                result: Ok(
                    json!({"ip":"192.0.2.3","model":"M","serial":"S","firmware":"F","port":37077}),
                ),
            })
            .unwrap();
            assert!(a.maintenance.review);
            a.request("reboot");
            let request = rx.try_recv().unwrap();
            assert_eq!(request["serial"], "S");
            assert_eq!(request["rpcRestart"] == true, rpc);
            if !onvif {
                assert_eq!(request["restartPort"], 37077);
            }
            assert_eq!(request["sdkRestart"] == true, !onvif && !legacy && !rpc);
            assert!(rx.try_recv().is_err());
            a.busy.clear();
        }
    }
    #[test]
    fn reboot_confirmation_passes_login_only_to_media() {
        for outcome in [
            "ok",
            "uncertain",
            "rejected",
            "malformed",
            "onvif",
            "disconnect",
        ] {
            let (tx, rx) = std::sync::mpsc::channel();
            let mut a = App::with_bridge(Bridge {
                tx,
                rx: std::sync::mpsc::channel().1,
            });
            a.devices=serde_json::from_value(json!([{"ip":"192.0.2.3","mac":"02-00-00-00-00-03","source":"SDK","onvif":"http://192.0.2.3/onvif","web":"http://192.0.2.3","info":{"serial":"S"},"model":"M","outside":false}])).unwrap();
            a.select_device(0);
            a.maintenance = Form::selected(4);
            a.maintenance.review = true;
            a.maintenance.onvif = outcome == "onvif";
            a.maintenance.serial = "S".into();
            a.maintenance.user = " tester ".into();
            a.maintenance.password = " mock secret ".into();
            if outcome == "disconnect" {
                drop(rx);
                a.confirm_maintenance(4);
                assert!(a.restart_login.is_none() && a.maintenance.password.is_empty());
                continue;
            }
            a.confirm_maintenance(4);
            let req = rx.try_recv().unwrap();
            assert_eq!(req["op"], "reboot");
            assert!(a.maintenance.password.is_empty());
            assert_eq!(a.restart_login.is_some(), outcome != "onvif");
            let result = match outcome {
                "rejected" => Err(bridge::Failure::rejected("test".into())),
                "uncertain" => Err(bridge::Failure::from(String::from("test"))),
                "malformed" => Ok(json!({})),
                _ => Ok(json!({"message":"ok"})),
            };
            let answer = a.accept_reply(Reply {
                op: "reboot".into(),
                result,
            });
            assert!(a.restart_login.is_none());
            if matches!(outcome, "rejected" | "malformed") {
                assert!(answer.is_err() && a.restart.is_none());
                continue;
            }
            a.simulate_stable_return();
            let probe = rx.try_recv().unwrap();
            assert_eq!(probe["op"], "return_status");
            assert!(probe.get("password").is_none() && probe.get("user").is_none());
            a.restart_reply(Reply {
                op: "return_status".into(),
                result: Ok(
                    json!({"ip":"192.0.2.3","online":true,"rtsp":true,"sdk":true,"identity":true}),
                ),
            });
            if outcome != "onvif" {
                let media = rx.try_recv().unwrap();
                assert_eq!(media["op"], "media_check");
                assert_eq!(media["user"], "tester");
                assert_eq!(media["password"], " mock secret ");
                a.restart_reply(Reply {
                    op: "media_check".into(),
                    result: Ok(json!({"ip":"192.0.2.3","live":30,"playback":30,"card":"growing","until":"2026-12-22 12:55:01"})),
                });
                assert!(!a.error);
            }
            assert!(a.restart.is_none() && rx.try_recv().is_err());
        }
    }
    #[test]
    fn backup_requires_explicit_review_and_identity() {
        for method in ["CGI", "SDK", "ONVIF"] {
            check_backup_review(method);
        }
    }
    fn check_backup_review(method: &str) {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut a = App::with_bridge(Bridge {
            tx,
            rx: std::sync::mpsc::channel().1,
        });
        a.devices=serde_json::from_value(json!([{"ip":"192.0.2.3","mac":"02-00-00-00-00-03","source":"SDK","onvif":"http://192.0.2.3/onvif","web":"http://192.0.2.3","info":{"serial":"S"},"model":"M","outside":false}])).unwrap();
        a.select_device(0);
        a.maintenance = Form::selected(6);
        assert!(a.maintenance.web());
        a.maintenance.onvif = method == "ONVIF";
        a.maintenance.sdk_backup = method == "SDK";
        a.maintenance.user = "test".into();
        a.maintenance.password = "demo".into();
        assert!(!a.maintenance.ready_for_review(&a.devices[0]));
        a.request("backup_review");
        assert!(rx.try_recv().is_err());
        a.maintenance.allow_http = true;
        a.request("camera_backup");
        assert!(rx.try_recv().is_err());
        a.review_maintenance();
        let req = rx.try_recv().unwrap();
        assert_eq!(req["op"], "backup_review");
        assert_eq!(req["mode"], if method == "ONVIF" { "onvif" } else { "web" });
        assert_eq!(req["sdkBackup"], method == "SDK");
        assert_eq!(req["backupPort"], if method == "SDK" { 37777 } else { 0 });
        let data = json!({"ip":"192.0.2.3","serial":"S","model":"M","hardware":"H","firmware":"F","transport":"http"});
        a.receive(Reply {
            op: "backup_review".into(),
            result: Ok(data),
        })
        .unwrap();
        assert!(a.maintenance.review && rx.try_recv().is_err());
        if method != "ONVIF" {
            a.maintenance.sdk_backup = method != "SDK";
            a.request("camera_backup");
            assert!(rx.try_recv().is_err());
            a.maintenance.sdk_backup = method == "SDK";
        }
        a.devices[0].mac = "02-00-00-00-00-04".into();
        a.request("camera_backup");
        assert!(rx.try_recv().is_err());
        a.devices[0].mac = "02-00-00-00-00-03".into();
        a.request("camera_backup");
        let r = rx.try_recv().unwrap();
        assert_eq!(r["reviewedModel"], "M");
        assert_eq!(r["serial"], "S");
        assert_eq!(r["backupTransport"], "http");
        assert!(a.maintenance.reviewed.is_null());
        a.receive(Reply {
            op: "camera_backup".into(),
            result: Ok(json!({"file":"sample.debackup","size":51,"sha256":"A".repeat(64)})),
        })
        .unwrap();
        assert_eq!(a.maintenance.receipt["size"], 51);
        a.request("check_backup");
        assert_eq!(rx.try_recv().unwrap(), json!({"op":"check_backup"}));
    }
    #[test]
    fn reviewed_file_bound_to_device_and_action() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut a = App::with_bridge(Bridge {
            tx,
            rx: std::sync::mpsc::channel().1,
        });
        a.devices=serde_json::from_value(json!([{"ip":"10.0.0.3","mac":"02-00-00-00-00-03","source":"SDK","onvif":"http://10.0.0.3/onvif","web":"http://10.0.0.3","info":{},"model":"M","outside":false}])).unwrap();
        a.select_device(0);
        a.maintenance.action = 2;
        a.maintenance.file = "test.bin".into();
        a.request("firmware");
        assert!(rx.try_recv().is_err());
        let hash = "A".repeat(64);
        let data = json!({"ip":"10.0.0.3","model":"M","hardware":"H","firmware":"1","serial":"S","artifact":{"sha256":hash,"size":3}});
        a.receive(Reply {
            op: "maintenance_identity".into(),
            result: Ok(data),
        })
        .unwrap();
        a.maintenance.file = "other.bin".into();
        a.request("firmware");
        assert!(rx.try_recv().is_err());
        a.maintenance.file = "test.bin".into();
        a.request("restore");
        assert!(rx.try_recv().is_err());
        a.request("firmware");
        let r = rx.try_recv().unwrap();
        assert_eq!(r["fileHash"], hash);
        assert_eq!(r["reviewedHardware"], "H");
        a.receive(Reply {
            op: "firmware".into(),
            result: Ok(json!({})),
        })
        .unwrap();
        a.maintenance.action = 2;
        a.maintenance.check_return = true;
        a.request("maintenance_identity");
        let r = rx.try_recv().unwrap();
        assert_eq!(r["serial"], "S");
        assert!(r.get("file").is_none());
        a.receive(Reply {
            op: "maintenance_identity".into(),
            result: Ok(
                json!({"ip":"10.0.0.3","serial":"S","hardware":"H","firmware":"2","model":"M"}),
            ),
        })
        .unwrap();
        assert!(!a.maintenance.review);
        assert_eq!(a.review.upload.unwrap().2.unwrap()["firmware"], "2");
    }
    #[test]
    fn choose_maintenance_for_device_state() {
        let f = Form::default();
        assert!(f.is_menu("ready") && f.is_menu(""));
        assert!(!f.is_menu("new"));
        for action in 0..6 {
            let chosen = Form::selected(action);
            assert!(!chosen.is_menu("ready") && !chosen.is_menu("new"));
            assert!(!chosen.review && chosen.password.is_empty());
        }
        assert!(Form {
            browse: true,
            ..Default::default()
        }
        .is_menu("new"));
    }
    #[test]
    fn protocol_defaults_and_ntp_review() {
        for action in 1..=5 {
            let f = Form {
                action,
                ..Default::default()
            };
            assert_eq!(f.web(), action >= 3);
        }
        let mut f = Form {
            action: 5,
            ..Default::default()
        };
        let current = json!({"enabled":true,"server":"time.example.org","port":123,"minutes":60});
        f.load_ntp(&current).unwrap();
        assert_eq!(f.proposal().unwrap(), current);
        f.enabled = false;
        assert_ne!(f.proposal().unwrap(), current);
        assert_eq!(f.original, current);
        for server in [
            "",
            "10.0.0.999",
            "invalid&name",
            "-x.test",
            "https://time.example.org",
        ] {
            f.server = server.into();
            assert!(f.proposal().is_none());
        }
        f.server = "10.0.0.1".into();
        assert!(f.proposal().is_some());
        f.minutes = "0".into();
        assert!(f.proposal().is_none());
        f.minutes = "5".into();
        f.port = "65536".into();
        assert!(f.proposal().is_none());
    }
}

impl App {
    fn confirm_maintenance(&mut self, action: usize) {
        self.maintenance.review = false;
        self.request(OPS[action]);
        self.maintenance.password.clear();
        self.maintenance.repeat.clear();
    }

    pub(super) fn maintenance_shortcuts(&mut self, ui: &mut egui::Ui) {
        if self.chosen.is_none() {
            return;
        }
        ui.collapsing("Atalhos de manutenção", |ui| {
            let state = self
                .chosen
                .and_then(|i| self.devices.get(i))
                .map(|d| d.detail("initialization"))
                .unwrap_or("");
            if let Some(action) = operation_menu(ui, state) {
                self.navigate(Page::Maintenance);
                self.maintenance = Form::selected(action);
            }
        });
    }
    fn review_maintenance(&mut self) {
        let action = self.maintenance.action;
        if action == 0 {
            self.maintenance.review = true;
        } else {
            self.maintenance.check_return = false;
            self.request(match action {
                6 => "backup_review",
                5 => "ntp_review",
                3 => "clock_review",
                _ => "maintenance_identity",
            });
        }
    }
    pub(super) fn maintenance_footer(&mut self, ctx: &egui::Context) {
        if self.page != Page::Maintenance
            || ctx.screen_rect().height() >= 600.
            || self.maintenance.review
        {
            return;
        }
        let Some(d) = self.chosen.and_then(|i| self.devices.get(i)) else {
            return;
        };
        let f = &self.maintenance;
        if d.blocked()
            || !f.receipt.is_null()
            || f.is_menu(d.detail("initialization"))
            || (f.action == 0 && d.detail("initialization") == "ready")
        {
            return;
        }
        let ready = self.busy.is_empty() && !self.confirm && f.ready_for_review(d);
        let mut next = false;
        egui::TopBottomPanel::bottom("maintenance-actions")
            .frame(
                egui::Frame::new()
                    .fill(Color32::WHITE)
                    .inner_margin(egui::Margin::symmetric(12, 5)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.strong(&d.ip);
                    caption(ui, LABELS[f.action]);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        next = primary(ui, f.next_label(), ready);
                    });
                });
            });
        if next {
            self.review_maintenance();
        }
    }
    pub(super) fn maintenance_ui(&mut self, ui: &mut egui::Ui) {
        if self.library_ui(ui) { return; }
        if ui.ctx().screen_rect().height() >= 550. {
            ui.heading("Manutenção");
        }
        let compact = ui.ctx().screen_rect().height() < 600.;
        if !compact
            || self
                .chosen
                .and_then(|i| self.devices.get(i))
                .is_none_or(|d| self.maintenance.is_menu(d.detail("initialization")))
        {
            self.compatibility_ui(ui);
        }
        if self.chosen.is_none() || self.devices.is_empty() {
            if ui.button("Verificar backup de câmera…").clicked() {
                self.request("check_backup");
                return;
            }
            let r = &self.maintenance.receipt;
            if let Some(file) = r["file"].as_str() {
                ui.colored_label(DARK_GREEN, "Integridade verificada");
                ui.label(format!(
                    "{} · Série {} · {} bytes",
                    r["model"].as_str().unwrap_or("—"),
                    r["serial"].as_str().unwrap_or("—"),
                    r["size"]
                ));
                ui.add(egui::Label::new(file).wrap().selectable(true));
                ui.add(
                    egui::Label::new(r["sha256"].as_str().unwrap_or(""))
                        .wrap()
                        .selectable(true),
                );
            }
        }
        if self.devices.is_empty() {
            ui.label(
                "Busque os dispositivos na interface de rede selecionada para escolher a câmera.",
            );
            if ui.button("Ir para descoberta").clicked() {
                self.page = Page::Discovery;
            }
            return;
        }
        let Some(d) = self.chosen.and_then(|i| self.devices.get(i)) else {
            caption(ui, "Selecione um dispositivo para continuar.");
            return;
        };
        if d.blocked() {
            ui.colored_label(Color32::DARK_RED, d.warning());
            return;
        }
        self.review.evidence(ui, d);
        let init = d.detail("initialization");
        if self.maintenance.is_menu(init) {
            if ui.add_enabled(self.busy.is_empty(), egui::Button::new("Diagnóstico de cartões e discos")).clicked() {
                self.health=Some(health::Check::disks(d.clone()));
            }
            if ui
                .add_enabled(
                    self.busy.is_empty(),
                    egui::Button::new("Consultar eventos e reinício automático"),
                )
                .clicked()
            {
                self.health = Some(health::Check::events(d.clone()));
            }
            if ui
                .add_enabled(
                    self.busy.is_empty(),
                    egui::Button::new("Configurar vídeo · Resolução, FPS, bitrate e codec"),
                )
                .clicked()
            {
                self.encoder = Some(encoder::Editor::new(vec![d.clone()]));
            }
            if let Some(action) = operation_menu(ui, init) {
                self.maintenance = Form::selected(action);
            }
            return;
        }
        let action = self.maintenance.action;
        ui.separator();
        let switch = ui
            .horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(LABELS[action])
                        .size(17.)
                        .strong()
                        .color(DARK_GREEN),
                );
                caption(
                    ui,
                    if self.maintenance.review {
                        "Revisão"
                    } else if action == 0 {
                        "Primeiro acesso"
                    } else {
                        "Acesso"
                    },
                );
                !self.maintenance.review && ui.button("Trocar operação").clicked()
            })
            .inner;
        if switch {
            self.maintenance = Form {
                browse: true,
                ..Default::default()
            };
            return;
        }
        if action == 6 && !self.maintenance.review {
            let form = &mut self.maintenance;
            caption(ui,"Cópia local separada do inventário. Apenas a conta atual do Windows poderá abrir o arquivo protegido. Este piloto não restaura a câmera.");
            if ui.button("Verificar cópia existente…").clicked() {
                form.password.clear();
                self.request("check_backup");
                return;
            }
            if let Some(path) = form.receipt["file"].as_str() {
                let r = &form.receipt;
                ui.colored_label(
                    DARK_GREEN,
                    format!(
                        "Integridade verificada · SHA-256 · {}",
                        r["method"].as_str().unwrap_or("Cópia local")
                    ),
                );
                ui.label(format!(
                    "{} · Série {} · Firmware {} · {} bytes",
                    r["model"].as_str().unwrap_or("—"),
                    r["serial"].as_str().unwrap_or("—"),
                    r["firmware"].as_str().unwrap_or("—"),
                    r["size"]
                ));
                ui.add(egui::Label::new(path).wrap().selectable(true));
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Copiar caminho").clicked() {
                        ui.ctx().copy_text(path.into());
                    }
                    if ui.button("Copiar SHA-256").clicked() {
                        ui.ctx()
                            .copy_text(r["sha256"].as_str().unwrap_or("").into());
                    }
                });
                if ui.button("Fechar comprovante").clicked() {
                    form.receipt = Value::Null;
                }
                return;
            }
            ui.separator();
            let mut method = form.backup_method();
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut method, "CGI", "Painel web (CGI)");
                ui.selectable_value(&mut method, "SDK", "SDK Intelbras/Dahua");
                ui.selectable_value(&mut method, "ONVIF", "ONVIF");
            });
            if method != form.backup_method() {
                *form = Form {
                    action: 6,
                    picked: true,
                    onvif: method == "ONVIF",
                    sdk_backup: method == "SDK",
                    ..Default::default()
                };
            }
            if form.sdk_backup {
                caption(ui,&format!("Acesso pelo painel web e exportação pelo SDK na porta {}. A série deve coincidir.",form.service_port(d)));
            }
            if form.endpoint(d).is_empty() || init == "new" {
                ui.label("Verifique a inicialização e o endereço do protocolo escolhido.");
                return;
            }
            if !form.endpoint(d).starts_with("https://") {
                ui.colored_label(
                    NEW_DEVICE,
                    "HTTP sem criptografia. A configuração pode conter dados sensíveis.",
                );
                ui.checkbox(&mut form.allow_http, "Confirmo que esta rede é confiável");
            }
        }
        if !self.maintenance.review {
            if action == 3 && !compact {
                caption(ui,"Ajuste único com a hora do computador. Para ajustes periódicos, use Gerenciar NTP.");
            }
            if action == 5 && !compact {
                caption(
                    ui,
                    "O servidor NTP mantém o horário atualizado em intervalos regulares.",
                );
            }
            if action == 4 {
                ui.colored_label(NEW_DEVICE,"A câmera ficará indisponível durante o reinício. As configurações serão mantidas.");
            }
        }
        if self.maintenance.review {
            ui.separator();
            if action == 5 {
                ui.strong(format!("NTP · {} · Painel web", d.ip));
                if self.maintenance.identity.contains("Atenção · relógio") {
                    ui.colored_label(NEW_DEVICE, &self.maintenance.identity);
                } else {
                    ui.label(&self.maintenance.identity);
                }
                if self.maintenance.editor(ui) {
                    self.request("ntp_apply");
                    self.maintenance = Form {
                        action,
                        ..Default::default()
                    };
                } else if ui.button("Cancelar e fechar consulta").clicked() {
                    self.maintenance = Form {
                        action,
                        ..Default::default()
                    };
                }
                return;
            }
            ui.strong(format!(
                "Confirmar {} em {}?",
                LABELS[action].to_lowercase(),
                d.ip
            ));
            if action > 0 {
                if self.maintenance.identity.contains("Atenção · relógio") {
                    ui.colored_label(NEW_DEVICE, &self.maintenance.identity);
                } else {
                    ui.label(&self.maintenance.identity);
                }
                if matches!(action, 1 | 2) {
                    ui.monospace(&self.maintenance.file);
                    let artifact = &self.maintenance.reviewed["artifact"];
                    ui.strong(format!("SHA-256 · {} bytes", artifact["size"]));
                    ui.add(
                        egui::Label::new(
                            RichText::new(artifact["sha256"].as_str().unwrap_or("—")).monospace(),
                        )
                        .wrap(),
                    );
                    caption(ui,"O hash identifica o arquivo revisado. Confira a procedência e a compatibilidade com o fabricante.");
                }
            }
            if action == 4 {
                ui.strong(format!(
                    "Reinício via {}",
                    self.maintenance.restart_method()
                ));
                if self.maintenance.restart_port > 0 {
                    ui.label(format!(
                        "MAC {} · Porta SDK {}",
                        d.mac, self.maintenance.restart_port
                    ));
                }
            }
            ui.label(match action {
                0=>"A conta admin será criada com a senha informada.",
                1=>"O backup substituirá a configuração atual e poderá alterar o IP e as credenciais.",
                3 if self.maintenance.ntp_active && self.maintenance.web()=>"NTP ativo. Para usar a hora manual, desative o NTP em Gerenciar NTP e consulte novamente.",
                3 if self.maintenance.web()=>"A câmera receberá a hora local do PC. Confira se os fusos horários coincidem.",
                3=>"A câmera passará ao modo manual e usará o horário UTC do PC.",
                6 if self.maintenance.web()=>"Identidade confirmada pelo painel. A exportação e a permissão serão verificadas ao criar a cópia protegida.",
                6=>"A câmera informou um endereço de exportação. A permissão de download será verificada ao criar a cópia. O arquivo .debackup será protegido pela conta atual do Windows.",
                4 if self.maintenance.web()=>"Interrompe o vídeo. Após 3 min de estabilidade, a conta da câmera será usada para testar o vídeo e a gravação no cartão. Nenhuma imagem será salva no PC.",
4=>"Interrompe o vídeo. A conta ONVIF não será usada no painel. Confira vídeo e gravação manualmente.",
                _=>"Confira o modelo e a revisão de hardware. Mantenha a alimentação até o fim da atualização.",
            });
            if action == 6 {
                let scheme = self.maintenance.reviewed["transport"]
                    .as_str()
                    .unwrap_or("")
                    .to_ascii_uppercase();
                if self.maintenance.sdk_backup {
                    ui.strong(format!(
                        "Identificação por {scheme} · SDK na porta {} · até 16 MiB",
                        self.maintenance.service_port(d)
                    ));
                } else {
                    ui.strong(format!(
                        "{} · Download por {scheme} · até 16 MiB",
                        self.maintenance.backup_method()
                    ));
                }
                if scheme == "HTTP" {
                    ui.colored_label(NEW_DEVICE, "O tráfego HTTP não é criptografado.");
                }
            }
            if ui.button("Voltar e revisar").clicked() {
                self.maintenance.review = false;
                return;
            }
            let mut allowed = true;
            if action == 3 && self.maintenance.ntp_active {
                if !self.maintenance.web() {
                    ui.checkbox(
                        &mut self.maintenance.disable_ntp,
                        "Autorizo desativar o NTP e usar o modo manual",
                    );
                }
                allowed = !self.maintenance.web() && self.maintenance.disable_ntp;
            }
            if primary(
                ui,
                if action == 6 {
                    "Criar cópia protegida"
                } else {
                    "Confirmar operação"
                },
                allowed,
            ) {
                self.confirm_maintenance(action);
            }
            return;
        }
        if action == 0 && d.detail("initialization") == "ready" {
            caption(
                ui,
                "Câmera já inicializada. Escolha outra operação ou atualize a busca após uma restauração.",
            );
            return;
        }
        if action == 0 {
            // Only an optional shortcut. CameraInit.Wizard verifies the executable before launch.
            static FOUND: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            let available = self.review.diagnostics["utility"]["ok"]
                .as_bool()
                .unwrap_or_else(|| {
                    *FOUND.get_or_init(|| {
                        ["ProgramFiles(x86)", "USERPROFILE"]
                            .iter()
                            .filter_map(std::env::var_os)
                            .any(|root| {
                                std::path::PathBuf::from(root)
                                    .join("IP Utility")
                                    .join("IP Utility.exe")
                                    .is_file()
                            })
                    })
                });
            if available && ui.button("Abrir IP Utility Next (opcional)…").clicked() {
                self.request("vendor_wizard");
                return;
            }
        }
        let form = &mut self.maintenance;
        if action == 0 {
            ui.label("Defina a senha inicial de admin. O SDK confere a identidade e o estado antes e depois do envio.");
            if d.outside {
                caption(ui,"Fora da sub-rede · a descoberta local usa o MAC. Inicializar mantém o IP atual. Depois, ajuste a rede em Configuração.");
            }
            ui.columns(2, |cols| {
                form_field(
                    &mut cols[0],
                    "Nova senha de admin",
                    &mut form.password,
                    true,
                );
                form_field(
                    &mut cols[1],
                    "Confirme a nova senha",
                    &mut form.repeat,
                    true,
                );
            });
        } else {
            if action == 4 {
                let (onvif, legacy_cgi, rpc) =
                    restart::select(ui, d, form.onvif, form.legacy_cgi, form.rpc);
                if (onvif, legacy_cgi, rpc) != (form.onvif, form.legacy_cgi, form.rpc) {
                    *form = Form {
                        action,
                        onvif,
                        legacy_cgi,
                        rpc,
                        ..Default::default()
                    };
                }
            } else if action == 3 {
                let mut web = form.web();
                protocol_selector(ui, &mut web);
                if web != form.web() {
                    *form = Form {
                        action,
                        onvif: !web,
                        ..Default::default()
                    };
                }
            }
            let web = form.web();
            caption(
                ui,
                if action == 4 && web && !form.rpc && !form.legacy_cgi {
                    "O SDK confirma a porta antes do envio."
                } else if compact && web {
                    "Use uma conta web com permissão de manutenção."
                } else if web {
                    "Use a conta do painel web com permissão de manutenção. A disponibilidade depende do modelo e firmware."
                } else {
                    if form.needs_file() {
                        "Confirme se o modelo aceita esta operação via ONVIF. Use uma conta autorizada e arquivo compatível com o modelo e a revisão de hardware."
                    } else {
                        "Use uma conta ONVIF com permissão de manutenção."
                    }
                },
            );
            self.vault.fill(
                ui,
                web,
                Some(d),
                &mut form.user,
                &mut form.password,
                &mut self.status,
            );
            login_fields(
                ui,
                if web {
                    "Usuário do painel web"
                } else {
                    "Usuário ONVIF"
                },
                &mut form.user,
                &mut form.password,
            );
        }
        if action == 0 {
            if d.detail("init_email") == "no" {
                form.email.clear();
                caption(ui, "Este equipamento não anunciou recuperação por e-mail.");
            } else {
                form_field(
                    ui,
                    "E-mail de recuperação (quando exigido pelo modelo)",
                    &mut form.email,
                    false,
                );
            }
            if d.mac.is_empty() {
                ui.label("Inicialização indisponível até que a descoberta identifique o MAC.");
            }
            if !form.repeat.is_empty() && form.repeat != form.password {
                ui.label("As senhas devem coincidir.");
            }
        } else if form.needs_file() {
            caption(
                ui,
                if action == 1 {
                    "Backup nativo compatível com a câmera. Não selecione arquivos .debackup do piloto."
                } else {
                    "Firmware oficial para o modelo e a revisão de hardware"
                },
            );
            if self.review.upload.as_ref().is_some_and(|(mac, old, _)| {
                mac == &d.mac
                    && (!mac.is_empty() || old["ip"] == d.ip)
                    && !different_serial(d.detail("serial"), old["serial"].as_str().unwrap_or(""))
            }) && primary(
                ui,
                "Conferir retorno · somente leitura",
                !form.user.trim().is_empty() && !form.password.is_empty(),
            ) {
                form.check_return = true;
                self.request("maintenance_identity");
                return;
            }
            let pick = ui
                .horizontal(|ui| {
                    let w = (ui.available_width() - 180.).max(100.);
                    ui.add(
                        egui::TextEdit::singleline(&mut form.file)
                            .margin(egui::Margin::symmetric(8, 7))
                            .desired_width(w)
                            .hint_text("Caminho do arquivo"),
                    )
                    .on_hover_text(&form.file);
                    ui.button("Selecionar arquivo…").clicked()
                })
                .inner;
            if let Some(name) = std::path::Path::new(form.file.trim()).file_name() {
                ui.strong(name.to_string_lossy().as_ref());
            }
            if pick {
                self.request("pick_file");
                return;
            }
        }
        if !compact && primary(ui, form.next_label(), form.ready_for_review(d)) {
            self.review_maintenance();
        }
    }
}
