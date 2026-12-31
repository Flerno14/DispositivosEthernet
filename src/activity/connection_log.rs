use super::*;
pub(super) mod report;

#[derive(Clone, PartialEq, Deserialize, serde::Serialize)]
pub(super) struct Sample {
    local: Ipv4Addr,
    adapter: String,
    https: bool,
    web_port: u16,
    web: bool,
    rtsp: Option<(u16, bool)>,
    service: Option<(u16, bool)>,
    ping: Option<bool>,
    ms: Option<u64>,
}

fn state(v: Option<bool>) -> &'static str {
    match v {
        Some(true) => "respondeu",
        Some(false) => "sem confirmação",
        None => "não testado",
    }
}
impl Sample {
    pub(super) fn capture(req: &Value, data: &Value) -> Option<Self> {
        if req["previous"] != data["ip"] || req["local"] != data["local"] {
            return None;
        }
        let (scheme, authority) = req["url"].as_str()?.strip_suffix('/')?.split_once("://")?;
        let https = match scheme {
            "https" => true,
            "http" => false,
            _ => return None,
        };
        let web_port = match authority.split_once(':') {
            Some((_, p)) => p.parse().ok()?,
            None => {
                if https {
                    443
                } else {
                    80
                }
            }
        };
        let endpoint = |port: &str, key: &str| -> Option<(u16, bool)> {
            let n = u16::try_from(req[port].as_u64()?).ok()?;
            if n == 0 {
                return None;
            }
            Some((n, data[key].as_bool()?))
        };
        Some(Self {
            local: req["local"].as_str()?.parse().ok()?,
            adapter: req["adapter"].as_str()?.to_string(),
            https,
            web_port,
            web: data["web"].as_bool()?,
            rtsp: endpoint("rtspPort", "rtsp"),
            service: endpoint("restartPort", "service"),
            ping: data["ping"].as_bool(),
            ms: data["pingMs"].as_u64(),
        })
    }
    pub(super) fn attention(&self) -> bool {
        !self.web
            || [self.rtsp, self.service]
                .into_iter()
                .flatten()
                .any(|(_, up)| !up)
    }
    fn ping_text(&self) -> String {
        match (self.ping, self.ms) {
            (Some(true), Some(ms)) => format!("{ms} ms"),
            (None, _) => "indisponível".into(),
            (v, _) => state(v).into(),
        }
    }
    fn services(&self) -> [(&'static str, Option<(u16, bool)>); 3] {
        [
            (
                if self.https { "HTTPS" } else { "HTTP" },
                Some((self.web_port, self.web)),
            ),
            ("RTSP", self.rtsp),
            ("Serviço TCP", self.service),
        ]
    }
    fn details(&self) -> Vec<String> {
        let mut lines = vec![format!("PC · {}   Ping · {}", self.local, self.ping_text())];
        for (label, endpoint) in self.services() {
            if let Some((p, ok)) = endpoint {
                lines.push(format!("{label} {p} · {}", state(Some(ok))));
            }
        }
        lines
    }
    fn changes(&self, old: &Self) -> Vec<String> {
        let mut changes = Vec::new();
        if self.local != old.local {
            changes.push(format!("IP do PC · {} → {}", old.local, self.local));
        }
        if self.adapter != old.adapter {
            changes.push("Interface de rede alterada.".into());
        }
        if self.ping != old.ping || self.ms != old.ms {
            changes.push(format!("Ping · {} → {}", old.ping_text(), self.ping_text()));
        }
        for ((label, current), (before, previous)) in
            self.services().into_iter().zip(old.services())
        {
            if current == previous && label == before {
                continue;
            }
            let describe = |name: &str, endpoint: Option<(u16, bool)>| match endpoint {
                Some((port, up)) => format!("{name} {port} · {}", state(Some(up))),
                None => format!("{name} não testado"),
            };
            changes.push(format!(
                "{} → {}",
                describe(before, previous),
                describe(label, current)
            ));
        }
        changes
    }
}

impl Activity {
    fn comparison(&self, index: usize) -> Vec<String> {
        let e = &self.events[index];
        let Some(now) = &e.connection else {
            return vec![];
        };
        let mut lines = now.details();
        let previous = self.events.iter().skip(index + 1).find_map(|prior| {
            if e.mac.is_empty() || prior.mac != e.mac || different_serial(&prior.serial, &e.serial)
            {
                return None;
            }
            Some((prior, prior.connection.as_ref()?))
        });
        if let Some((prior, old)) = previous {
            lines.push(format!("Comparação com {}", prior.when));
            if prior.serial.trim().is_empty() || e.serial.trim().is_empty() {
                lines.push("Associação somente por MAC.".into());
            }
            let mut changes = now.changes(old);
            if e.target != prior.target {
                changes.insert(
                    0,
                    format!("IP do equipamento · {} → {}", prior.target, e.target),
                );
            }
            if changes.is_empty() {
                changes.push("Nenhuma mudança nos dados testados.".into());
            }
            lines.extend(changes);
        } else {
            lines.push("Sem teste detalhado anterior compatível neste perfil.".into());
        }
        lines
    }
    fn draw_sample(&self, ui: &mut egui::Ui, index: usize) {
        let e = &self.events[index];
        let lines = self.comparison(index);
        for line in &lines {
            ui.add(egui::Label::new(line).wrap());
        }
        if ui.button("Copiar comparação").clicked() {
            ui.ctx().copy_text(format!(
                "{} · {} · {} · {}\r\n{}",
                e.when,
                e.target,
                e.mac,
                e.serial,
                lines.join("\r\n")
            ));
        }
    }
    pub(super) fn connection_details(&self, ui: &mut egui::Ui, index: usize) {
        if self.events[index].connection.is_none() {
            return;
        }
        egui::CollapsingHeader::new("Detalhes da conexão")
            .id_salt(("connection", index, &self.events[index].when))
            .show(ui, |ui| self.draw_sample(ui, index));
    }
    pub(crate) fn connection_history(&self, ui: &mut egui::Ui, d: &Device) {
        let Some(key) = favorites::normalized_mac(&d.mac).filter(|_| !d.blocked()) else {
            return;
        };
        let serial = d.detail("serial");
        let indices = self
            .events
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                e.connection.is_some() && e.mac == key && !different_serial(&e.serial, serial)
            })
            .map(|(i, _)| i)
            .take(10)
            .collect::<Vec<_>>();
        if indices.is_empty() {
            return;
        }
        egui::CollapsingHeader::new("Histórico de conexão")
            .id_salt(("device_checks", &key))
            .show(ui, |ui| {
                caption(
                    ui,
                    "Até 10 testes recentes neste perfil. Consulte os demais em Histórico.",
                );
                if serial.trim().is_empty() {
                    caption(ui, "Equipamento associado somente pelo MAC.");
                }
                for (pos, i) in indices.into_iter().enumerate() {
                    let e = &self.events[i];
                    ui.push_id(i, |ui| {
                        egui::CollapsingHeader::new(&e.when)
                            .default_open(pos == 0)
                            .show(ui, |ui| {
                                ui.label(format!("{} · {}", e.target, e.result));
                                self.draw_sample(ui, i);
                            });
                    });
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const MAC: &str = "02-00-00-00-00-01";
    fn example() -> Sample {
        Sample::capture(&json!({"url":"http://192.0.2.8:8080/","adapter":"nic","local":"192.0.2.2","previous":"192.0.2.8","rtspPort":554,"restartPort":37777,"user":"private-user","password":"private-password"}),
        &json!({"ip":"192.0.2.8","local":"192.0.2.2","ping":true,"pingMs":5,"web":true,"rtsp":true,"service":true,"token":"private-token"})).unwrap()
    }
    fn add(a: &mut Activity, mac: &str, sn: &str, ip: &str, s: Sample) {
        a.record_event(
            "connectivity",
            ip.into(),
            "teste",
            mac,
            sn,
            s.attention(),
            Some(s),
        );
    }
    #[test]
    fn changes_and_attention() {
        let before = example();
        let mut after = before.clone();
        assert!(!after.attention() && after.changes(&before).is_empty());
        after.ping = Some(false);
        after.ms = None;
        assert!(!after.attention());
        after.rtsp = Some((8554, false));
        after.service = None;
        after.web_port = 443;
        after.https = true;
        after.adapter = "second".into();
        after.local = "192.0.2.3".parse().unwrap();
        let lines = after.changes(&before).join(" ");
        for text in [
            "5 ms",
            "HTTP 8080",
            "HTTPS 443",
            "RTSP 554",
            "RTSP 8554",
            "não testado",
            "Interface",
            "192.0.2.3",
        ] {
            assert!(lines.contains(text), "{text}");
        }
        assert!(after.attention());
    }
    #[test]
    fn matches_mac_and_serial_across_ip_changes() {
        let mut a = Activity::default();
        add(&mut a, MAC, "s1", "192.0.2.8", example());
        add(&mut a, MAC, "other", "192.0.2.9", example());
        add(&mut a, "02-00-00-00-00-02", "s1", "192.0.2.10", example());
        a.record_for("connectivity", "192.0.2.11".into(), "old", MAC, "S1");
        add(&mut a, MAC, "S1", "192.0.2.12", example());
        let text = a.comparison(0).join(" ");
        assert!(text.contains("192.0.2.8 → 192.0.2.12"));
        assert!(!text.contains("somente por MAC"));
        add(&mut a, MAC, "", "192.0.2.13", example());
        assert!(a.comparison(0).join(" ").contains("somente por MAC"));
    }
    #[test]
    fn persists_without_secrets_and_reads_legacy() {
        let root = std::env::temp_dir().join(format!("connection-log-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let path = root.join("log.json");
        fs::write(
            &path,
            r#"[{"when":"test","action":"old","target":"","result":"old"}]"#,
        )
        .unwrap();
        let mut a = Activity::from_path(Some(path.clone()));
        assert_eq!(a.events.len(), 1);
        add(&mut a, MAC, "SN1", "192.0.2.8", example());
        let file = fs::read_to_string(&path).unwrap();
        assert!(!file.contains("private-") && !file.contains("http://"));
        let mut reopened = Activity::from_path(Some(path.clone()));
        assert_eq!(reopened.events.len(), 2);
        assert!(reopened.events[0].connection.as_ref() == Some(&example()));
        assert!(reopened.events[1].connection.is_none());
        assert!(Activity::from_path(Some(root.join("other.json")))
            .events
            .is_empty());
        reopened.events.clear();
        reopened.persist();
        assert!(Activity::from_path(Some(path.clone())).events.is_empty());
        fs::remove_file(&path).unwrap();
        fs::remove_file(path.with_extension("lock")).unwrap();
        fs::remove_dir(root).unwrap();
    }
}
