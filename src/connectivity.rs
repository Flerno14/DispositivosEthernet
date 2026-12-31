use super::*;

#[derive(Default)]
pub(super) struct State {
    target: Value,
    lines: Vec<String>,
}
impl State {
    pub(super) fn request(&self) -> Value {
        self.target.clone()
    }
}

fn port(value: &str) -> Option<u16> {
    value.parse::<u16>().ok().filter(|n| *n > 0)
}

fn target(d: &Device, link: &Link) -> Result<Value, &'static str> {
    if !link.usable() || validate_static(&link.ip, &link.mask, "", false).is_err() {
        return Err("Selecione uma interface IPv4 conectada.");
    }
    if d.blocked()
        || matches!(d.source.as_str(), "" | "Cache ARP" | "Resposta ICMP")
        || favorites::normalized_mac(&d.mac).is_none()
    {
        return Err("Repita a busca para confirmar o equipamento e o MAC.");
    }
    if d.ip == link.ip
        || validate_static(&d.ip, &link.mask, "", false).is_err() && !d.outside
        || validate_static(&d.ip, "255.255.255.255", "", false).is_err()
        || (!d.detail("mask").is_empty()
            && validate_static(&d.ip, d.detail("mask"), "", false).is_err())
    {
        return Err("Confira o endereço e a máscara do equipamento.");
    }
    let scheme = if d.web.starts_with("https://") {
        "https"
    } else {
        "http"
    };
    let authority = d
        .web
        .split_once("://")
        .and_then(|(_, s)| s.split('/').next())
        .unwrap_or("");
    let valid = authority == d.ip
        || authority
            .strip_prefix(&format!("{}:", d.ip))
            .and_then(port)
            .is_some();
    if !valid || !batch::valid_url(d, &d.web) {
        return Err("Sem endereço web confirmado para este IP.");
    }
    let video = if d.has_video() {
        if d.detail("rtspPort").is_empty() {
            554
        } else {
            port(d.detail("rtspPort")).unwrap_or(0)
        }
    } else {
        0
    };
    Ok(
        json!({"op":"connectivity","mode":"web","url":format!("{scheme}://{authority}/"),"adapter":link.id,
        "local":link.ip,"previous":d.ip,"mac":d.mac,"restartPort":port(d.detail("port")).unwrap_or(0),"rtspPort":video}),
    )
}

fn describe(req: &Value, data: &Value) -> Result<(Vec<String>, String), String> {
    if !req["previous"].is_string()
        || req["previous"] != data["ip"]
        || req["local"] != data["local"]
    {
        return Err("Resposta de outro endereço ou interface. Repita o teste.".into());
    }
    let mut lines = Vec::new();
    lines.push(match data["ping"].as_bool() {
        Some(true) => format!(
            "Ping · {} ms",
            data["pingMs"].as_u64().ok_or("Tempo de ping ausente.")?
        ),
        Some(false) => "Ping · sem resposta".into(),
        None => "Ping · indisponível".into(),
    });
    let mut ok = 0;
    let mut count = 0;
    for (key, label) in [
        (
            "web",
            format!("Painel · {}", req["url"].as_str().unwrap_or("")),
        ),
        ("rtsp", format!("RTSP · {}", req["rtspPort"])),
        ("service", format!("Serviço TCP · {}", req["restartPort"])),
    ] {
        if key == "rtsp" && req["rtspPort"] == 0 || key == "service" && req["restartPort"] == 0 {
            continue;
        }
        let received = data[key]
            .as_bool()
            .ok_or("Resultado de serviço incompleto.")?;
        count += 1;
        if received {
            ok += 1;
        }
        lines.push(format!(
            "{label} · {}",
            if received {
                "respondeu"
            } else {
                "sem confirmação"
            }
        ));
    }
    if ok > 0 && data["ping"] == false {
        lines.push("Há serviço respondendo mesmo sem retorno do ping.".into());
    }
    if ok == 0 {
        lines.push("Confira o endereço, as portas e a rota antes de concluir que o equipamento está desligado.".into());
    }
    let summary = format!("{ok} de {count} serviços responderam");
    lines.insert(0, format!("{} · {summary}", activity::now()));
    Ok((lines, summary))
}

impl App {
    pub(super) fn test_connectivity(&mut self) {
        if !self.busy.is_empty() {
            return;
        }
        let Some(d) = self.chosen.and_then(|i| self.devices.get(i)) else {
            return;
        };
        let Ok(req) = target(d, &self.connection()) else {
            return;
        };
        self.connectivity = State {
            target: req,
            lines: Vec::new(),
        };
        self.firewall.refresh();
        self.request("connectivity");
    }
    pub(super) fn finish_connectivity(&mut self, data: &Value) -> Result<(), String> {
        let fresh = self
            .chosen
            .and_then(|i| self.devices.get(i))
            .and_then(|d| target(d, &self.connection()).ok());
        if fresh.as_ref() != Some(&self.connectivity.target) {
            self.connectivity = State::default();
            return Err("Seleção alterada. Repita o teste.".into());
        }
        let (lines, summary) = describe(&self.connectivity.target, data)?;
        self.connectivity.lines = lines;
        self.status = summary;
        Ok(())
    }
    pub(super) fn connectivity_ui(&self, ui: &mut egui::Ui, d: &Device) -> (bool, String) {
        let link = self.connection();
        let mut lines = vec![
            self.firewall.discovery_status(&link, &d.ip),
            "A regra UDP de descoberta não determina o acesso aos serviços TCP.".into(),
        ];
        let mut start = false;
        match target(d, &link) {
            Err(e) => lines.push(e.into()),
            Ok(req) => {
                start = ui
                    .add_enabled(self.busy.is_empty(), egui::Button::new("Testar conexão"))
                    .clicked();
                if self.connectivity.target == req {
                    lines.extend(self.connectivity.lines.iter().cloned());
                }
                lines.push("Sem login. Ping pela rota do Windows. Respostas dos serviços não confirmam identidade nem transmissão de vídeo.".into());
            }
        }
        for line in &lines {
            ui.add(egui::Label::new(line).wrap());
        }
        self.activity.connection_history(ui, d);
        (start, lines.join("\r\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> (Device, Link) {
        let d=serde_json::from_value(json!({"ip":"192.0.2.20","mac":"02-00-00-00-00-01","source":"SDK","model":"Camera","web":"http://192.0.2.20:8080/private?token=secret","onvif":"","outside":false,"info":{"videoInputs":"1","port":"37777"}})).unwrap();
        let l = Link {
            ip: "192.0.2.10".into(),
            up: true,
            id: "nic".into(),
            mask: "255.255.255.0".into(),
            ..Default::default()
        };
        (d, l)
    }
    #[test]
    fn rejects_unconfirmed_or_unrelated() {
        let (mut d, l) = fixture();
        for source in ["Cache ARP", "Resposta ICMP", ""] {
            d.source = source.into();
            assert!(target(&d, &l).is_err());
        }
        d.source = "SDK".into();
        d.info.insert("conflict".into(), "true".into());
        assert!(target(&d, &l).is_err());
        d.info.remove("conflict");
        for url in [
            "http://192.0.2.21/",
            "http://user@192.0.2.20/",
            "http://192.0.2.20:0/",
        ] {
            d.web = url.into();
            assert!(target(&d, &l).is_err());
        }
    }
    #[test]
    fn skip_switch_and_unknown_ports() {
        let (mut d, l) = fixture();
        assert_eq!(target(&d, &l).unwrap()["rtspPort"], 554);
        d.info.insert("rtspPort".into(), "8554".into());
        assert_eq!(target(&d, &l).unwrap()["rtspPort"], 8554);
        d.model = "Smart S2110G".into();
        d.info.remove("port");
        let req = target(&d, &l).unwrap();
        assert_eq!(req["rtspPort"], 0);
        assert_eq!(req["restartPort"], 0);
        let (lines, summary) = describe(
            &req,
            &json!({"ip":d.ip,"local":l.ip,"ping":false,"web":true}),
        )
        .unwrap();
        assert!(summary.starts_with("1 de 1") && lines.join(" ").contains("mesmo sem"));
    }
    #[test]
    fn manual_no_credentials_and_stale_response() {
        let (d, l) = fixture();
        let (tx, rx) = std::sync::mpsc::channel();
        let mut app = App::with_bridge(Bridge {
            tx,
            rx: std::sync::mpsc::channel().1,
        });
        app.devices.push(d);
        app.links.push(l);
        app.chosen = Some(0);
        app.password = "secret".into();
        app.user = "private".into();
        let path =
            std::env::temp_dir().join(format!("de-connectivity-{}.json", std::process::id()));
        app.activity = activity::Activity::from_path(Some(path.clone()));
        app.test_connectivity();
        app.test_connectivity();
        let req = rx.try_recv().unwrap();
        assert!(rx.try_recv().is_err());
        assert_eq!(req["op"], "connectivity");
        assert_eq!(req["url"], "http://192.0.2.20:8080/");
        assert!(
            req.get("password").is_none()
                && req.get("user").is_none()
                && !req.to_string().contains("secret")
        );
        let data = json!({"ip":"192.0.2.20","local":"192.0.2.10","ping":true,"pingMs":5,"web":true,"rtsp":false,"service":true});
        app.receive(Reply {
            op: "connectivity".into(),
            result: Ok(data.clone()),
        })
        .unwrap();
        assert!(app.status.starts_with("2 de 3") && app.busy.is_empty());
        assert!(app.connectivity.lines.join(" ").contains("5 ms"));
        let stored = std::fs::read_to_string(&path).unwrap();
        let entries: Value = serde_json::from_str(&stored).unwrap();
        assert_eq!(entries[0]["connection"]["rtsp"], json!([554, false]));
        assert_eq!(entries[0]["attention"], true);
        assert_eq!(entries[0]["mac"], "02-00-00-00-00-01");
        assert!(!stored.contains("secret") && !stored.contains("private"));
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_file(path.with_extension("lock")).unwrap();
        app.chosen = None;
        assert!(app.finish_connectivity(&data).is_err());
        assert!(app.connectivity.lines.is_empty());
        assert!(describe(&req, &json!({"ip":"192.0.2.21","local":"192.0.2.10"})).is_err());
    }
}
