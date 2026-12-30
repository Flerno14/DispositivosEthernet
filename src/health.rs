use super::*;
#[cfg(test)]
mod disk_tests;
mod disks;
#[derive(PartialEq)]
enum Stage {
    Form,
    Network,
    Media,
    Done,
}

pub(super) struct Check {
    disks: Option<disks::Report>,
    timeline: Option<timeline::Timeline>,
    device: Device,
    stage: Stage,
    user: String,
    password: String,
    notice: String,
    probe: Value,
    rows: Vec<(&'static str, String)>,
    ok: bool,
    start: Instant,
}
pub(super) fn match_device<'a>(devices: &'a [Device], mac: &str, sn: &str) -> Option<&'a Device> {
    let key = favorites::normalized_mac(mac)?;
    let mut it = devices
        .iter()
        .filter(|d| favorites::normalized_mac(&d.mac).as_ref() == Some(&key));
    let d = it.next()?;
    (it.next().is_none()
        && !d.blocked()
        && !sn.trim().is_empty()
        && d.detail("serial").eq_ignore_ascii_case(sn))
    .then_some(d)
}
impl Check {
    pub(super) fn new(device: Device) -> Self {
        Self {
            disks: None,
            timeline: None,
            device,
            stage: Stage::Form,
            user: String::new(),
            password: String::new(),
            notice: String::new(),
            probe: Value::Null,
            rows: vec![],
            ok: false,
            start: Instant::now(),
        }
    }
    pub(super) fn events(device: Device) -> Self {
        Self {
            timeline: Some(timeline::Timeline::new()),
            ..Self::new(device)
        }
    }
    pub(super) fn disks(device: Device) -> Self {
        Self {
            disks: Some(Default::default()),
            ..Self::new(device)
        }
    }
    fn query(&self) -> &'static str {
        if self.disks.is_some() {
            "storage_health"
        } else if self.timeline.is_some() {
            "timeline"
        } else {
            "media_check"
        }
    }
    pub(super) fn running(&self) -> bool {
        matches!(self.stage, Stage::Network | Stage::Media)
    }
    fn summary(&self) -> String {
        self.rows
            .iter()
            .map(|(k, v)| format!("{k} · {v}"))
            .collect::<Vec<_>>()
            .join(" | ")
    }
    fn prepare(&mut self, link: &Link) -> Value {
        let d = &self.device;
        self.probe = restart::Recovery::resumed(true).request(d, d.detail("serial"), 0);
        self.probe["local"] = json!(link.ip);
        self.probe["adapter"] = json!(link.id);
        if let Some(r) = &self.disks {
            self.probe["storageSdk"] = json!(r.sdk);
        }
        self.stage = Stage::Network;
        self.start = Instant::now();
        self.probe.clone()
    }
    fn accept(&mut self, reply: Reply) -> Option<Value> {
        let net = self.stage == Stage::Network;
        if !self.running() || reply.op != if net { "return_status" } else { self.query() } {
            return None;
        }
        let services_ok = self.ok;
        self.ok = false;
        let data = match &reply.result {
            Ok(v) if v["ip"] == self.device.ip => v,
            Err(e) if e.message.contains("recusado") => {
                self.rows.push((
                    "Acesso",
                    "Recusado. Confira usuário, senha e permissões do painel.".into(),
                ));
                return None;
            }
            Err(_) if !net && self.disks.is_some() => {
                self.rows.push(("Consulta","Sem dados. Confira a série e a permissão da conta. Se o método não for compatível, selecione o outro.".into()));
                return None;
            }
            _ => {
                self.rows.push((
                    "Consulta",
                    "Resposta indisponível ou identidade divergente. Atualize a busca.".into(),
                ));
                return None;
            }
        };
        if net {
            let mut missing = false;
            for (key, label) in [
                ("online", "Painel web"),
                ("sdk", "Porta SDK"),
                ("rtsp", "RTSP"),
            ] {
                if let Some(r) = &self.disks {
                    if key != if r.sdk { "sdk" } else { "online" } {
                        continue;
                    }
                }
                let yes = data[key] == true;
                missing |= !yes;
                self.rows.push((
                    label,
                    if yes {
                        "Disponível"
                    } else {
                        "Sem confirmação"
                    }
                    .into(),
                ));
            }
            let same = data["identity"] == true && data["mismatch"] != true;
            self.rows.push((
                "MAC e série",
                if same {
                    "Confirmados"
                } else {
                    "Sem confirmação. Atualize a busca."
                }
                .into(),
            ));
            let sdk = self.disks.as_ref().is_some_and(|r| r.sdk);
            if !same || data[if sdk { "sdk" } else { "online" }] != true {
                return None;
            }
            self.ok = !missing;
            self.stage = Stage::Media;
            let mut req = restart::media_request(
                self.probe.take(),
                std::mem::take(&mut self.user),
                std::mem::take(&mut self.password),
            );
            if self.disks.is_some() {
                req["op"] = json!("storage_health");
                if let Some(n) = data["port"].as_u64().filter(|p| (1..=65535).contains(p)) {
                    req["restartPort"] = json!(n);
                }
            }
            if let Some(t) = &self.timeline {
                req["op"] = json!("timeline");
                req["eventHours"] = json!(t.hours);
                req["allEvents"] = json!(t.all);
            }
            return Some(req);
        }
        if let Some(r) = &mut self.disks {
            self.ok = r.load(data, &mut self.rows);
            return None;
        }
        if let Some(t) = &mut self.timeline {
            self.ok = t.load(data, &mut self.rows);
            return None;
        }
        let stamp = |key: &str| {
            data[key]
                .as_str()
                .filter(|s| {
                    s.len() == 19 && s.bytes().all(|b| b.is_ascii_digit() || b" :-".contains(&b))
                })
                .unwrap_or("indisponível")
                .to_owned()
        };
        let frames = |key: &str| match data[key].as_u64() {
            Some(n) if n >= 3 => format!("{n} quadros decodificados"),
            _ if data["decoderUnavailable"] == true => "Decodificador indisponível".into(),
            _ => "Sem confirmação".into(),
        };
        self.rows.push(("Vídeo ao vivo", frames("live")));
        self.rows.push((
            "Cartão",
            match data["card"].as_str() {
                Some("growing" | "short") => format!("Gravação avançou até {}", stamp("until")),
                Some("absent") => "Cartão não identificado".into(),
                Some("error") => "Sem escrita ou em verificação".into(),
                Some(code) if restart::storage_note(code).is_some() => {
                    restart::storage_note(code).unwrap().into()
                }
                Some("unsupported") => {
                    "Consulta indisponível. Confira suporte e permissões.".into()
                }
                Some("pending") => {
                    "Sem avanço no intervalo. Confira agenda e gravação por evento.".into()
                }
                _ => "Índice indisponível".into(),
            },
        ));
        self.rows.push((
            "Reprodução",
            if data["card"] == "growing" {
                frames("playback")
            } else {
                "Sem trecho recente suficiente para testar".into()
            },
        ));
        self.rows.push(("Hora da câmera", stamp("cameraTime")));
        self.ok = services_ok && restart::report_media(reply, &self.device.ip).0;
        None
    }
}
impl App {
    fn finish_health(&mut self) {
        let h = self.health.as_mut().unwrap();
        h.password = String::new();
        h.user.clear();
        h.stage = Stage::Done;
        h.rows.push(("Fim no PC", activity::now()));
        self.busy.clear();
        self.error = !h.ok;
        self.status = format!(
            "{} · {}",
            h.device.ip,
            if h.ok && h.disks.is_some() {
                "Consulta de armazenamento concluída"
            } else if h.ok && h.timeline.is_some() {
                "Consulta de eventos concluída"
            } else if h.ok {
                "Vídeo e gravação confirmados"
            } else {
                "Diagnóstico com pendências"
            }
        );
        self.activity.record_classified(
            if h.disks.is_some() {
                "storage_health"
            } else if h.timeline.is_some() {
                "timeline"
            } else {
                "health"
            },
            h.device.ip.clone(),
            &h.summary(),
            &h.device.mac,
            h.device.detail("serial"),
            !h.ok,
        );
    }
    pub(super) fn health_reply(&mut self, reply: Reply) {
        let Some(h) = self.health.as_mut() else {
            return;
        };
        if !h.running()
            || (h.stage == Stage::Network && reply.op != "return_status")
            || (h.stage == Stage::Media && reply.op != h.query())
        {
            return;
        }

        let interval = reply.result.as_ref().ok().and_then(|v| {
            Some((
                v["localSince"].as_str()?.to_owned(),
                v["pc"].as_str()?.to_owned(),
            ))
        });
        if let Some(req) = h.accept(reply) {
            if self.bridge.tx.send(req).is_ok() {
                return;
            }
            h.rows.push(("Consulta", "Componente indisponível".into()));
            h.ok = false;
        }
        if let (Some(t), Some((from, to))) = (&mut h.timeline, interval) {
            self.activity
                .add_local_events(&h.device, &from, &to, &mut t.entries);
        }
        self.finish_health();
    }
    pub(super) fn health_ui(&mut self, ctx: &egui::Context) {
        let link = self.connection();
        let Some(h) = self.health.as_mut() else {
            return;
        };
        let d = &h.device.clone();
        let mut close = false;
        let mut run = false;
        let mut again = false;
        let mut export = None;
        egui::Modal::new(egui::Id::new("camera-health")).show(ctx,|ui|{
 ui.set_width((ctx.screen_rect().width()-56.).clamp(245.,if h.disks.is_some(){650.}else{510.}));
 ui.heading(if h.disks.is_some(){"Diagnóstico de cartões e discos"}else if h.timeline.is_some(){"Eventos e reinício automático"}else{"Verificar vídeo e cartão"});
 ui.horizontal_wrapped(|ui|{ui.strong(&d.ip);caption(ui,&d.model);});
 ui.separator();
 egui::ScrollArea::vertical().max_height((ctx.screen_rect().height()-185.).max(110.)).show(ui,|ui|{
 if h.stage==Stage::Form {
 if let Some(r)=&mut h.disks{r.options(ui);}else if let Some(t)=&mut h.timeline{t.options(ui);}else{caption(ui,"Canal 1 · Fluxo principal e gravação recente no cartão. A câmera permanece ligada.");}
 if !link.usable(){ui.label("Selecione uma interface conectada em Descoberta.");}
 else if d.blocked() || favorites::normalized_mac(&d.mac).is_none() || d.detail("serial").trim().is_empty() || !batch::valid_url(d,&d.web){
 ui.label("Confira o MAC, a série e o painel web na ficha. Resolva conflitos antes de verificar.");
 }else{
 ui.add_space(8.);
 self.vault.fill(ui,true,Some(d),&mut h.user,&mut h.password,&mut h.notice);
 caption(ui,"Usuário do painel web");
 ui.add(egui::TextEdit::singleline(&mut h.user).desired_width(f32::INFINITY));
 caption(ui,"Senha");
 let pass=ui.add(egui::TextEdit::singleline(&mut h.password).password(true).desired_width(f32::INFINITY));
 if !h.notice.is_empty(){ui.label(&h.notice);}
 let valid=self.busy.is_empty()&&!h.user.trim().is_empty()&&!h.password.is_empty();
 run=primary(ui,if h.disks.is_some(){"Consultar armazenamento"}else if h.timeline.is_some(){"Consultar eventos e agenda"}else{"Iniciar verificação"},valid)||(valid&&pass.lost_focus()&&ui.input(|i|i.key_pressed(egui::Key::Enter)));
 }
 }
 if h.running(){
 ui.horizontal_wrapped(|ui|{ui.spinner();ui.strong(if h.stage==Stage::Network{"Conferindo serviços e identidade"}else if h.disks.is_some(){"Consultando armazenamento"}else if h.timeline.is_some(){"Consultando logs e agenda"}else{"Verificando gravação e vídeo"});ui.label(format!("{} s",h.start.elapsed().as_secs()));});
 if h.disks.is_none()&&h.timeline.is_none(){caption(ui,"A comparação do cartão usa duas leituras com 28 segundos de intervalo.");}
 }
 if h.stage==Stage::Done{ui.colored_label(if h.ok{DARK_GREEN}else{NEW_DEVICE},if h.ok&&(h.timeline.is_some()||h.disks.is_some()){"Consulta concluída"}else if h.ok{"Vídeo e gravação confirmados"}else{"Verificação com pendências"});}
 for (label,value) in &h.rows{detail_row(ui,label,value);}
 if h.stage==Stage::Done{if let Some(t)=&mut h.timeline{t.show(ui);}if let Some(r)=&h.disks{r.show(ui);}}
 });
 if !h.running(){
 ui.separator();
 ui.horizontal_wrapped(|ui|{
 if h.stage==Stage::Done{
 again=ui.button("Verificar novamente").clicked();
 if let Some(r)=&h.disks{if ui.add_enabled(r.has_units(),egui::Button::new("Exportar CSV")).clicked(){export=r.export(d);if export.is_none(){h.notice="Sem unidades para exportar.".into();}}}
 if ui.button("Copiar resumo").clicked(){ctx.copy_text(format!("{} · {} · {}\n{}",d.model,d.ip,d.mac,h.summary().replace(" | ","\n")));h.notice="Diagnóstico copiado".into();}
 if h.notice=="Diagnóstico copiado"||h.notice=="Sem unidades para exportar."{caption(ui,&h.notice);}
 }
 close=ui.button("Fechar").clicked()||ui.input(|i|i.key_pressed(egui::Key::Escape));
 });
 }
 });
        if let Some((text, n)) = export {
            self.export_catalog(text, n);
            return;
        }
        if close {
            self.health = None;
        } else if again {
            self.health = Some(if let Some(r) = &h.disks {
                let mut next = Check::disks(d.clone());
                next.disks.as_mut().unwrap().sdk = r.sdk;
                next
            } else if let Some(t) = &h.timeline {
                let mut next = Check::events(d.clone());
                if let Some(n) = &mut next.timeline {
                    n.hours = t.hours;
                    n.all = t.all;
                }
                next
            } else {
                Check::new(d.clone())
            });
        } else if run {
            let q = h.prepare(&link);
            self.busy = "health".into();
            if self.bridge.tx.send(q).is_err() {
                h.rows.push(("Consulta", "Componente indisponível".into()));
                self.finish_health();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn camera() -> Device {
        serde_json::from_value(json!({"ip":"192.0.2.8","mac":"02-00-00-00-00-08","model":"Example","source":"SDK","onvif":"","web":"http://192.0.2.8","outside":false,"info":{"serial":"ABC"}})).unwrap()
    }
    fn begin() -> Check {
        let mut h = Check::new(camera());
        h.user = "operator".into();
        h.password = "fictional".into();
        let q = h.prepare(&Link {
            ip: "192.0.2.1".into(),
            up: true,
            ..Default::default()
        });
        assert_eq!(q["op"], "return_status");
        assert_eq!(q["checkIdentity"], true);
        assert!(q.get("password").is_none() && q.get("user").is_none());
        h
    }
    fn sample() -> Value {
        json!({"ip":"192.0.2.8","online":true,"sdk":true,"rtsp":true,"identity":true,"mismatch":false})
    }
    #[test]
    fn timeline_checks_identity_then_reads_without_reboot() {
        let mut h = begin();
        h.timeline = Some(timeline::Timeline::new());
        let q = h
            .accept(Reply {
                op: "return_status".into(),
                result: Ok(sample()),
            })
            .unwrap();
        assert_eq!(q["op"], "timeline");
        assert_eq!(q["eventHours"], 24);
        assert_eq!(q["allEvents"], false);
        assert!(h.password.is_empty());
        let data = json!({"ip":"192.0.2.8","schedule":"Desativado","logs":true,"events":[]});
        assert!(h
            .accept(Reply {
                op: "timeline".into(),
                result: Ok(data)
            })
            .is_none());
        assert!(h.ok && h.summary().contains("Desativado"));
    }
    #[test]
    fn no_credentials_for_unverified_target() {
        for (field, val) in [
            ("identity", json!(false)),
            ("mismatch", json!(true)),
            ("ip", json!("192.0.2.99")),
            ("online", json!(false)),
        ] {
            let mut h = begin();
            let mut v = sample();
            v[field] = val;
            assert!(h
                .accept(Reply {
                    op: "return_status".into(),
                    result: Ok(v)
                })
                .is_none());
            assert!(!h.ok);
        }
    }
    #[test]
    fn diagnostic_needs_live_and_recent_playback() {
        for (card, live, play, ok) in [
            ("growing", 10, 10, true),
            ("pending", 10, 0, false),
            ("absent", 10, 0, false),
            ("growing", 0, 10, false),
            ("growing", 10, 0, false),
        ] {
            let mut h = begin();
            let req = h
                .accept(Reply {
                    op: "return_status".into(),
                    result: Ok(sample()),
                })
                .unwrap();
            assert_eq!(req["op"], "media_check");
            assert_eq!(req["password"], "fictional");
            assert!(h.password.is_empty());
            let result = json!({"ip":"192.0.2.8","card":card,"live":live,"playback":play,"until":"2026-12-22 09:05:00","cameraTime":"2026-12-22 09:05:02","other":"fictional"});
            assert!(h
                .accept(Reply {
                    op: "media_check".into(),
                    result: Ok(result)
                })
                .is_none());
            assert_eq!(h.ok, ok);
            assert!(!h.summary().contains("fictional"));
            assert!(h.summary().contains("09:05:02"));
        }
    }
    #[test]
    fn history_requires_unique_mac_and_serial() {
        let mut ds = vec![camera()];
        let mac = ds[0].mac.clone();
        assert!(match_device(&ds, &mac, "XYZ").is_none());
        ds[0].ip = "192.0.2.55".into();
        assert_eq!(match_device(&ds, &mac, "ABC").unwrap().ip, "192.0.2.55");
        ds.push(camera());
        assert!(match_device(&ds, &mac, "ABC").is_none());
    }
}

#[cfg(test)]
mod integration {
    use super::*;
    #[test]
    fn modal_routes_only_read_requests_and_finishes() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut app = App::with_bridge(Bridge {
            tx,
            rx: std::sync::mpsc::channel().1,
        });
        let d:Device=serde_json::from_value(json!({"ip":"192.0.2.8","mac":"02-00-00-00-00-08","model":"Example","source":"SDK","onvif":"","web":"http://192.0.2.8","outside":false,"info":{"serial":"ABC"}})).unwrap();
        app.health = Some(Check::new(d));
        let ctx = egui::Context::default();
        navigation::style(&ctx);
        let draw = |a: &mut App| {
            for w in [360., 720.] {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(w, 440.),
                        )),
                        ..Default::default()
                    },
                    |ctx| a.health_ui(ctx),
                );
            }
        };
        draw(&mut app);
        let h = app.health.as_mut().unwrap();
        h.user = "tester".into();
        h.password = "example-password".into();
        let q = h.prepare(&Link {
            ip: "192.0.2.1".into(),
            up: true,
            ..Default::default()
        });
        assert_eq!(q["op"], "return_status");
        app.busy = "health".into();
        app.receive(Reply {
            op: "return_status".into(),
            result: Ok(
                json!({"ip":"192.0.2.8","online":true,"identity":true,"sdk":true,"rtsp":true}),
            ),
        })
        .unwrap();
        assert_eq!(rx.try_recv().unwrap()["op"], "media_check");
        draw(&mut app);
        app.receive(Reply{op:"media_check".into(),result:Ok(json!({"ip":"192.0.2.8","card":"growing","live":40,"playback":30,"until":"2026-12-22 08:00:00"}))}).unwrap();
        draw(&mut app);
        assert!(rx.try_recv().is_err() && app.busy.is_empty() && !app.error);
        let h = app.health.unwrap();
        assert!(
            h.stage == Stage::Done && h.password.is_empty() && h.summary().contains("Fim no PC")
        );
    }
}
