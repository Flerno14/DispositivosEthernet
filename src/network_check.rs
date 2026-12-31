use super::*;
use std::net::Ipv4Addr;

#[derive(Default)]
struct Report {
    facts: Vec<String>,
    alerts: Vec<String>,
    notes: Vec<String>,
}
fn shown(value: &str) -> &str {
    if value.trim().is_empty() {
        "não informado"
    } else {
        value.trim()
    }
}
fn network(ip: Ipv4Addr, prefix: u8) -> Ipv4Addr {
    (u32::from(ip) & (u32::MAX << (32 - prefix))).into()
}
fn local(a: Ipv4Addr, b: Ipv4Addr, n: u8) -> bool {
    network(a, n) == network(b, n)
}
impl Report {
    fn inspect(link: &Link, d: &Device, when: &str, partial: bool) -> Self {
        let mut r = Self::default();
        let mask = d.detail("mask").trim();
        let gw = d.detail("gateway").trim();
        let cached = d.source == "Cache ARP";
        let address = if cached && !d.detail("arp_candidates").is_empty() {
            d.detail("arp_candidates")
        } else {
            &d.ip
        };
        r.facts.push(format!("Busca · {}", shown(when)));
        r.facts.push(format!(
            "PC · {} · {} · {}",
            shown(&link.name),
            shown(&link.ip),
            shown(&link.mask)
        ));
        r.facts.push(format!(
            "{} · {}",
            if cached { "Cache ARP" } else { "Equipamento" },
            shown(address)
        ));
        r.facts.push(format!("MAC · {}", shown(&d.mac)));
        r.facts
            .push(format!("Origem · {}", shown(d.detail("origins"))));
        if partial {
            r.notes
                .push("Busca parcial. Repita a descoberta para conferir as pendências.".into());
        }
        if !link.usable() {
            r.alerts
                .push("Interface sem conexão IPv4. Confira a placa selecionada.".into());
        }
        if d.blocked() {
            r.alerts.push(d.warning());
        }
        if cached {
            r.notes.push("Somente cache ARP. O endereço pode estar desatualizado. Repita a busca para confirmar o IP.".into());
            return r;
        }
        if favorites::normalized_mac(&d.mac).is_none() {
            r.notes
                .push("MAC não confirmado. Confira a identidade antes de configurar.".into());
        }
        if d.source == "Resposta ICMP" {
            r.notes.push("O endereço respondeu a ping. Isso não confirma o modelo nem os serviços da câmera.".into());
        }
        if d.blocked() {
            return r;
        }
        r.facts
            .push(format!("Máscara do equipamento · {}", shown(mask)));
        r.facts
            .push(format!("Gateway do equipamento · {}", shown(gw)));
        let Ok(ip) = d.ip.trim().parse::<Ipv4Addr>() else {
            r.alerts
                .push("IPv4 do equipamento inválido. Atualize a busca.".into());
            return r;
        };
        if validate_static(&d.ip, "255.255.255.255", "", false).is_err() {
            r.alerts
                .push("O endereço não é um IPv4 de equipamento válido.".into());
            return r;
        }
        let pc = link.ip.trim().parse::<Ipv4Addr>().ok().filter(|_| link.up);
        if pc == Some(ip) {
            r.alerts.push("O IP coincide com o da interface selecionada. Confira o MAC antes de alterar a rede.".into());
        }
        let outbound = match (pc, mask_prefix(&link.mask)) {
            (Some(host), Some(n)) if validate_static(&link.ip, &link.mask, "", false).is_ok() => {
                let same = local(host, ip, n);
                r.facts
                    .push(format!("Rede do PC · {}/{n}", network(host, n)));
                r.facts.push(format!(
                    "PC → equipamento · {}",
                    if same { "local" } else { "fora da sub-rede" }
                ));
                if !same {
                    r.notes.push(
                        "Fora da sub-rede do PC. Confira a interface e a rota para o equipamento."
                            .into(),
                    );
                }
                Some(same)
            }
            _ => {
                r.notes
                    .push("Sem IPv4 e máscara válidos na interface para comparar as redes.".into());
                None
            }
        };
        let Some(n) = mask_prefix(mask) else {
            if mask.is_empty() {
                r.notes.push(
                    "Máscara ausente. Não foi possível avaliar o retorno nem validar o gateway."
                        .into(),
                );
            } else {
                r.alerts.push(
                    "Máscara do equipamento inválida ou descontínua. Confira a configuração IPv4."
                        .into(),
                );
            }
            return r;
        };
        if validate_static(&d.ip, mask, "", false).is_err() {
            r.alerts.push("O IP corresponde à rede ou ao broadcast nessa máscara. Confira o endereço do equipamento.".into());
            return r;
        }
        r.facts
            .push(format!("Rede do equipamento · {}/{n}", network(ip, n)));
        let inbound = pc.map(|host| local(ip, host, n));
        if let Some(back) = inbound {
            r.facts.push(format!(
                "Equipamento → PC · {}",
                if back { "local" } else { "fora da sub-rede" }
            ));
            if let Some(out) = outbound {
                if out != back {
                    r.alerts.push("Apenas um lado considera o outro local. Confira as duas máscaras e a rota de retorno.".into());
                } else if mask_prefix(&link.mask) != Some(n) {
                    r.notes.push("As máscaras têm prefixos diferentes. Confirme se isso faz parte do plano da rede.".into());
                }
            }
        }
        if gw.is_empty() || gw == "0.0.0.0" {
            r.notes.push(if inbound==Some(false){"Gateway ausente ou não informado. Confira como o equipamento retorna à rede do PC."}else{"Gateway ausente ou não informado. A comunicação na mesma sub-rede dispensa gateway."}.into());
        } else if validate_static(&d.ip, mask, gw, true).is_err() {
            r.alerts.push(if gw.parse::<Ipv4Addr>().ok()==Some(ip){"O gateway repete o IP do equipamento. Confira o endereço do roteador."}else{"Gateway inválido para a rede do equipamento. Confira o IP do roteador e a máscara."}.into());
        } else {
            r.facts
                .push("Gateway válido para a máscara informada.".into());
        }
        r
    }
    fn summary(&self) -> &'static str {
        if !self.alerts.is_empty() {
            "Revisar configuração ou identidade"
        } else if !self.notes.is_empty() {
            "Pontos a conferir"
        } else {
            "Sem inconsistências nos dados analisados"
        }
    }
    fn text(&self) -> String {
        let mut lines = vec!["Diagnóstico de rede".to_string(), self.summary().into()];
        lines.extend(self.facts.iter().cloned());
        lines.extend(self.alerts.iter().map(|s| format!("Alerta · {s}")));
        lines.extend(self.notes.iter().cloned());
        lines.push(LIMIT.into());
        lines.join("\r\n")
    }
}
const LIMIT:&str="A comparação usa dados da busca. O teste de serviços é opcional. Alterações em edição não entram na comparação.";
pub(super) enum CheckAction {
    Test,
    History(String, String),
}
impl App {
    pub(super) fn apply_check_action(&mut self, action: CheckAction) {
        match action {
            CheckAction::Test => self.test_connectivity(),
            CheckAction::History(mac, serial) => {
                self.navigate(Page::History);
                if self.page == Page::History {
                    self.activity.open_device_connections(mac, serial);
                }
            }
        }
    }
    pub(super) fn network_check_ui(
        &self,
        ui: &mut egui::Ui,
        d: &Device,
        place: &str,
    ) -> Option<CheckAction> {
        let mut action = None;
        egui::CollapsingHeader::new("Diagnóstico de rede")
            .id_salt((place, &d.ip, &d.mac))
            .show(ui, |ui| {
                let r = Report::inspect(
                    &self.connection(),
                    d,
                    &self.activity.refreshed,
                    self.activity.partial_scan,
                );
                let (clicked, extra) = self.connectivity_ui(ui, d);
                if clicked { action=Some(CheckAction::Test); }
                if let Some((mac,serial))=self.activity.history_key(d){
                    if ui.add_enabled(self.busy.is_empty() && !self.confirm && !self.batch.locked(),egui::Button::new("Ver histórico completo")).on_hover_text("Testes salvos deste equipamento no perfil atual, inclusive em endereços anteriores.").clicked(){
                        action=Some(CheckAction::History(mac,serial));
                    }
                }
                ui.separator();
                let color = if !r.alerts.is_empty() {
                    Color32::DARK_RED
                } else if r.notes.is_empty() {
                    DARK_GREEN
                } else {
                    SLATE
                };
                ui.colored_label(color, r.summary());
                for a in &r.alerts {
                    ui.colored_label(Color32::DARK_RED, a);
                }
                for note in &r.notes {
                    ui.label(note);
                }
                ui.separator();
                for fact in &r.facts {
                    ui.add(egui::Label::new(fact).wrap().selectable(true));
                }
                caption(ui, LIMIT);
                if ui
                    .button("Copiar diagnóstico")
                    .on_hover_text("Inclui IP, MAC e dados da rede.")
                    .clicked()
                {
                    ui.ctx().copy_text(format!("{}\r\n{}", r.text(), extra));
                }
            });
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn check(ip: &str, mask: &str, gw: &str) -> (Link, Device) {
        let link = Link {
            ip: "192.0.2.10".into(),
            mask: "255.255.255.0".into(),
            up: true,
            ..Default::default()
        };
        let d=serde_json::from_value(json!({"ip":ip,"mac":"02-00-00-00-00-01","info":{"mask":mask,"gateway":gw,"serial":"hidden-serial"},"source":"SDK","web":"http://unused","onvif":"","outside":false,"model":"test"})).unwrap();
        (link, d)
    }
    fn inspect(l: &Link, d: &Device) -> Report {
        Report::inspect(l, d, "test", false)
    }
    #[test]
    fn same_network_without_exposing_credentials() {
        let (l, d) = check("192.0.2.15", "255.255.255.0", "192.0.2.1");
        let r = inspect(&l, &d);
        assert!(r.alerts.is_empty() && r.notes.is_empty());
        let s = r.text();
        assert!(
            s.contains("192.0.2.0/24") && !s.contains("hidden-serial") && !s.contains("unused")
        );
    }
    #[test]
    fn two_directions() {
        let (mut l, mut d) = check("192.0.2.155", "255.255.255.128", "192.0.2.129");
        assert!(inspect(&l, &d).alerts[0].contains("Apenas um"));
        l.mask = "255.255.255.128".into();
        assert!(inspect(&l, &d).alerts.is_empty());
        d.info.insert("mask".into(), "255.255.255.0".into());
        assert!(inspect(&l, &d).alerts[0].contains("Apenas um"));
    }
    #[test]
    fn gateway_and_host_limits() {
        for gw in [
            "192.0.2.15",
            "192.0.2.0",
            "192.0.2.255",
            "198.51.100.1",
            "bad",
        ] {
            let (l, d) = check("192.0.2.15", "255.255.255.0", gw);
            assert!(!inspect(&l, &d).alerts.is_empty());
        }
        for gw in ["", "0.0.0.0"] {
            let (l, d) = check("192.0.2.15", "255.255.255.0", gw);
            let r = inspect(&l, &d);
            assert!(r.alerts.is_empty() && !r.notes.is_empty());
        }
        for ip in ["192.0.2.0", "192.0.2.255", "192.0.2.10", "not-ip"] {
            let (l, d) = check(ip, "255.255.255.0", "");
            assert!(!inspect(&l, &d).alerts.is_empty());
        }
        let (l, d) = check("192.0.2.11", "255.255.255.254", "192.0.2.10");
        assert!(inspect(&l, &d).alerts.is_empty());
    }
    #[test]
    fn partial_cache_or_conflict() {
        let (mut l, mut d) = check("192.0.2.11", "255.0.255.0", "192.0.2.1");
        assert!(!inspect(&l, &d).alerts.is_empty());
        d.info.remove("mask");
        assert!(!inspect(&l, &d).notes.is_empty());
        d.source = "Cache ARP".into();
        d.info
            .insert("arp_candidates".into(), "192.0.2.11, 192.0.2.12".into());
        let s = Report::inspect(&l, &d, "", true).text();
        assert!(s.contains("Busca parcial") && s.contains("192.0.2.12") && !s.contains("Gateway"));
        d.info.insert("conflict".into(), "true".into());
        assert!(!inspect(&l, &d).alerts.is_empty());
        l.up = false;
        assert!(inspect(&l, &d).alerts.len() >= 2);
    }

    #[test]
    fn narrow_panel_is_read_only() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut app = App::with_bridge(Bridge {
            tx,
            rx: std::sync::mpsc::channel().1,
        });
        let (link, d) = check("192.0.2.155", "255.255.255.128", "192.0.2.129");
        app.links = vec![link];
        for w in [250., 780.] {
            let ctx = egui::Context::default();
            ctx.style_mut(|s| s.animation_time = 0.);
            let frame = |events| {
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(w, 1200.),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default()
                            .show(ctx, |ui| app.network_check_ui(ui, &d, "test"));
                    },
                )
            };
            frame(vec![]);
            let pos = egui::pos2(50., 16.);
            let click = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            frame(vec![
                egui::Event::PointerMoved(pos),
                click(true),
                click(false),
            ]);
            frame(vec![]);
            let out = frame(vec![]);
            assert!(out.shapes.iter().any(|s|matches!(&s.shape,egui::Shape::Text(t) if t.galley.text()=="Copiar diagnóstico" && t.pos.x + t.galley.size().x <= w)));
        }
        assert!(rx.try_recv().is_err());
    }
}
