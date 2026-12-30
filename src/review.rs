use super::*;
#[derive(Default)]
pub(super) struct Review {
    pub network: Option<(Value, Value)>,
    pub diagnostics: Value,
    pub clock: Option<(String, Value)>,
    pub upload: Option<(String, Value, Option<Value>)>,
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compare_fields_individually() {
        let mut plan =
            json!({"address":"10.0.0.2","prefix":24,"dhcp":false,"oldGateway":"10.0.0.1"});
        let mut read = json!({"address":"10.0.0.2","observed":"10.0.0.2","prefix":24,"dhcp":false,"gateway":"10.0.0.1"});
        assert!(confirmed(&plan, &read));
        for (key, v) in [
            ("prefix", json!(23)),
            ("gateway", json!("10.0.0.10")),
            ("dhcp", json!(true)),
            ("address", json!("10.0.0.9")),
        ] {
            let mut changed = read.clone();
            changed[key] = v;
            assert!(!confirmed(&plan, &changed));
            for (k, _) in FIELDS {
                assert_eq!(matches_field(&plan, &changed, k), key != k);
            }
            changed[key] = Value::Null;
            assert!(!confirmed(&plan, &changed));
        }
        plan["dhcp"] = json!(true);
        read["dhcp"] = json!(true);
        read["gateway"] = json!("");
        read["prefix"] = json!(22);
        read["address"] = json!("10.0.0.66");
        assert!(!confirmed(&plan, &read));
        read["observed"] = read["address"].clone();
        assert!(confirmed(&plan, &read));
        assert_eq!(field("prefix", &json!(22)), "255.255.252.0");
    }
    #[test]
    fn signed_offsets_and_absent_measurements() {
        let s = clock_text(&json!({"basis":"UTC","beforeSeconds":-3600.0,"afterSeconds":1.2}));
        assert!(s.contains("-3600.0") && s.contains("+1.2") && s.contains("UTC"));
        assert!(clock_text(&json!({"basis":"CGI","beforeSeconds":0.0})).contains("Indisponível"));
    }
    #[test]
    fn gateway_write_once_only() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut app = App::with_bridge(Bridge {
            tx,
            rx: std::sync::mpsc::channel().1,
        });
        app.links.push(Link {
            id: "eth".into(),
            ip: "10.0.0.10".into(),
            up: true,
            ..Default::default()
        });
        app.verification = Some(
            json!({"op":"verify_mac","adapter":"eth","mode":"onvif","mac":"02-00-00-00-00-01","gateway":"10.0.0.1","finishGateway":true}),
        );
        for readonly in [false, true, true] {
            app.retry_password = "sample".into();
            app.request("verify_mac");
            let r = rx.try_recv().unwrap();
            assert_eq!(r["op"], "verify_mac");
            assert_eq!(r["verifyOnly"], readonly);
            app.busy.clear();
        }
    }
    #[test]
    fn local_check_without_link_or_credentials() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut a = App::with_bridge(Bridge {
            tx,
            rx: std::sync::mpsc::channel().1,
        });
        a.password = "sample".into();
        a.request("compatibility");
        assert_eq!(rx.try_recv().unwrap(), json!({"op":"compatibility"}));
        a.receive(Reply {
            op: "compatibility".into(),
            result: Ok(json!({"sdk":{"ok":false},"ffmpeg":"Não localizado"})),
        })
        .unwrap();
        assert!(a.web && !a.review.diagnostics.is_null());
    }
}
fn show(v: &Value) -> &str {
    v.as_str().filter(|s| !s.is_empty()).unwrap_or("—")
}
fn field(key: &str, v: &Value) -> String {
    match key {
        "prefix" => v
            .as_u64()
            .filter(|n| (1..=32).contains(n))
            .map(|n| std::net::Ipv4Addr::from(u32::MAX << (32 - n)).to_string())
            .unwrap_or("—".into()),
        "dhcp" => match v.as_bool() {
            Some(true) => "Ativo",
            Some(false) => "Inativo",
            None => "—",
        }
        .into(),
        "gateway" if v == "" => "Nenhum".into(),
        _ => show(v).into(),
    }
}
fn expected<'a>(plan: &'a Value, key: &str) -> &'a Value {
    if key == "gateway" && plan[key].is_null() {
        &plan["oldGateway"]
    } else {
        &plan[key]
    }
}
fn matches_field(plan: &Value, read: &Value, key: &str) -> bool {
    let v = &read[key];
    if v.is_null() {
        return false;
    }
    let valid = match key {
        "address" => {
            v.as_str()
                .is_some_and(|s| s.parse::<std::net::Ipv4Addr>().is_ok())
                && *v == read["observed"]
        }
        "gateway" => v
            .as_str()
            .is_some_and(|s| s.is_empty() || s.parse::<std::net::Ipv4Addr>().is_ok()),
        "prefix" => v.as_u64().is_some_and(|n| (1..=32).contains(&n)),
        "dhcp" => v.is_boolean(),
        _ => false,
    };
    let wanted = expected(plan, key);
    valid
        && (v == wanted
            || (key != "dhcp" && plan["dhcp"] == true && read["dhcp"] == true)
            || (key == "gateway" && wanted.is_null()))
}
const FIELDS: [(&str, &str); 4] = [
    ("address", "IPv4"),
    ("prefix", "Máscara"),
    ("gateway", "Gateway"),
    ("dhcp", "DHCP"),
];
pub(super) fn confirmed(plan: &Value, read: &Value) -> bool {
    FIELDS.iter().all(|(key, _)| matches_field(plan, read, key))
}
fn proposal(p: &Value, key: &str, old: &str) -> (String, bool) {
    if key != "dhcp" && p["dhcp"] == true {
        return ("Automático".into(), p["oldDhcp"] != true);
    }
    if key == "gateway" && p[key].is_null() {
        return ("Preservar".into(), false);
    }
    let v = expected(p, key);
    (
        field(key, v),
        !v.is_null() && (v != &p[old] || (key != "dhcp" && p["oldDhcp"] == true)),
    )
}
#[test]
fn compares_explicit_and_automatic_fields() {
    let mut p = json!({"previous":"192.0.2.1","address":"192.0.2.2","oldPrefix":24,"prefix":24,"oldGateway":"192.0.2.3","oldDhcp":false,"dhcp":false});
    assert!(proposal(&p, "address", "previous").1);
    assert!(!proposal(&p, "prefix", "oldPrefix").1);
    assert_eq!(
        proposal(&p, "gateway", "oldGateway"),
        ("Preservar".into(), false)
    );
    p["dhcp"] = json!(true);
    assert_eq!(
        proposal(&p, "address", "previous"),
        ("Automático".into(), true)
    );
}
pub(super) fn network_ui(ui: &mut egui::Ui, p: &Value, actual: Option<&Value>) {
    caption(ui, "* Campo com alteração proposta");
    egui::ScrollArea::horizontal()
        .id_salt("network_table")
        .show(ui, |ui| {
            ui.spacing_mut().interact_size.y = 21.;
            egui::Grid::new("compare_network")
                .spacing([12., 5.])
                .striped(true)
                .show(ui, |ui| {
                    for title in ["Campo", "Anterior", "Proposto"] {
                        ui.strong(title);
                    }
                    if actual.is_some() {
                        ui.strong("Relido");
                        ui.strong("Estado");
                    }
                    ui.end_row();
                    for ((key, label), old) in
                        FIELDS
                            .into_iter()
                            .zip(["previous", "oldPrefix", "oldGateway", "oldDhcp"])
                    {
                        let (proposed, changed) = proposal(p, key, old);
                        if changed {
                            ui.colored_label(DARK_GREEN, format!("{label} *"));
                        } else {
                            ui.label(label);
                        }
                        ui.monospace(field(key, &p[old]));
                        if changed {
                            ui.label(
                                RichText::new(proposed)
                                    .monospace()
                                    .strong()
                                    .color(DARK_GREEN)
                                    .background_color(SELECT),
                            );
                        } else {
                            ui.monospace(proposed);
                        }
                        if let Some(r) = actual {
                            ui.monospace(field(key, &r[key]));
                            if matches_field(p, r, key) {
                                ui.colored_label(DARK_GREEN, "Confere");
                            } else {
                                ui.colored_label(
                                    NEW_DEVICE,
                                    if r[key].is_null() {
                                        "Pendente"
                                    } else {
                                        "Diverge"
                                    },
                                );
                            }
                        }
                        ui.end_row();
                    }
                });
        });
}
pub(super) fn clock_text(data: &Value) -> String {
    let seconds = |k: &str| {
        data[k]
            .as_f64()
            .map(|v| format!("{v:+.1} s"))
            .unwrap_or("Indisponível".into())
    };
    format!(
        "{} · Antes {} · Depois {}",
        show(&data["basis"]),
        seconds("beforeSeconds"),
        seconds("afterSeconds")
    )
}
pub(super) fn valid_file(data: &Value) -> bool {
    data["artifact"]["sha256"]
        .as_str()
        .is_some_and(|v| v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit()))
        && data["artifact"]["size"].as_u64().is_some_and(|n| n > 0)
}
impl App {
    pub(super) fn compatibility_ui(&mut self, ui: &mut egui::Ui) {
        ui.collapsing("Diagnóstico de compatibilidade",|ui|{
            caption(ui,"Verifica os componentes e o SDK da edição em uso, sem conectar à câmera.");
            if ui.button("Verificar componentes").clicked(){self.request("compatibility");}
            let data=&self.review.diagnostics;
            if data.is_null(){return}
            ui.label(format!("{} · Interface {} bits · Motor {} bits · CLR {}",show(&data["when"]),data["uiBits"],data["bits"],show(&data["framework"])));
            for (key,label) in [("utility","IP Utility Next (opcional)"),("sdk","SDK incorporado Intelbras/Dahua")]{
                let v=&data[key];
                ui.colored_label(if v["ok"]==true{DARK_GREEN}else if key=="utility"{SLATE}else{NEW_DEVICE},format!("{label} · {} · {}",show(&v["version"]),show(&v["state"])));
            }
            let host=&data["sdkHost"];
            ui.colored_label(if host["ok"]==true{DARK_GREEN}else{NEW_DEVICE},format!("NetSDK · {}",show(&host["state"])));
            ui.label(format!("FFmpeg · {}",show(&data["ffmpeg"])));
            caption(ui,"O SDK complementa a busca local e atende à busca por faixa e à inicialização. O FFmpeg atende ao vídeo RTSP. O painel web CGI funciona de forma independente.");
        });
    }
}
impl Review {
    pub(super) fn evidence(&self, ui: &mut egui::Ui, d: &Device) {
        if let Some((mac, data)) = &self.clock {
            if mac == &d.mac
                && (!mac.is_empty() || data["ip"] == d.ip)
                && !different_serial(d.detail("serial"), data["serial"].as_str().unwrap_or(""))
            {
                ui.strong(format!(
                    "Última conferência do relógio · {}",
                    show(&data["when"])
                ));
                ui.label(clock_text(data));
                ui.label(show(&data["message"]));
                caption(ui,"Diferença estimada entre câmera e PC. Valor positivo indica câmera adiantada. No CGI, confira se os fusos coincidem.");
            }
        }
        if let Some((mac, old, current)) = &self.upload {
            if mac != &d.mac
                || (mac.is_empty() && old["ip"] != d.ip)
                || different_serial(d.detail("serial"), old["serial"].as_str().unwrap_or(""))
            {
                return;
            }
            ui.strong(format!(
                "Conferência após manutenção · Série {}",
                show(&old["serial"])
            ));
            if let Some(new) = current {
                for (key, label) in [
                    ("model", "Modelo"),
                    ("hardware", "ID de hardware"),
                    ("firmware", "Firmware"),
                ] {
                    let before = show(&old[key]);
                    let after = show(&new[key]);
                    let status = if before == "—" || after == "—" {
                        "Dados incompletos"
                    } else if before == after {
                        "Igual"
                    } else {
                        "Alterado"
                    };
                    ui.label(format!("{label} · {before} → {after} · {status}"));
                }
            } else {
                caption(ui,"Após o retorno, selecione firmware ou restauração, informe o acesso ONVIF e clique em Conferir retorno.");
            }
        }
    }
}
