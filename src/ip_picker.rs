use super::*;
use std::{collections::HashMap, net::Ipv4Addr, sync::mpsc::TryRecvError};

fn number(s: &str) -> Option<u32> {
    s.trim().parse::<Ipv4Addr>().ok().map(u32::from)
}
fn subnet(l: &Link) -> Option<(u32, u32)> {
    let ip = number(&l.ip)?;
    let mask = number(&l.mask)?;
    if !l.up
        || !Ipv4Addr::from(ip).is_private()
        || mask.leading_ones() != mask.count_ones()
        || !(8..=30).contains(&mask.count_ones())
    {
        return None;
    }
    Some((ip & mask, ip | !mask))
}
fn bounds(l: &Link, a: &str, b: &str) -> Result<(u32, u32), &'static str> {
    let (net, bc) =
        subnet(l).ok_or("Escolha uma interface conectada com IPv4 privado e máscara válida.")?;
    validate_range(a, b)?;
    let pair = (number(a).unwrap(), number(b).unwrap());
    if pair.0 < net
        || pair.1 > bc
        || ![pair.0, pair.1]
            .iter()
            .all(|v| Ipv4Addr::from(*v).is_private())
    {
        return Err("Use uma faixa da sub-rede privada da interface selecionada.");
    }
    Ok(pair)
}
#[derive(Default)]
pub(super) struct Picker {
    pub(super) open: bool,
    link: Link,
    port: usize,
    start: String,
    end: String,
    known: HashMap<u32, String>,
    worker: Option<Bridge>,
    control: bridge::ScanControl,
    scan: Option<Scan>,
    error: String,
    selected: Option<u32>,
    only: bool,
}
impl App {
    pub(super) fn open_picker(&mut self, i: usize) {
        let link = self.connection();
        let mut p = Picker {
            open: true,
            link,
            port: i,
            ..Default::default()
        };
        if let Some((net, bc)) = subnet(&p.link) {
            let base = number(&p.link.ip).unwrap() & !255;
            p.start = Ipv4Addr::from((base + 1).max(net + 1)).to_string();
            p.end = Ipv4Addr::from((base + 254).min(bc - 1)).to_string();
        }
        for ip in self.inventory.saved_ips() {
            p.reserve(ip, "Inventário")
        }
        for d in &self.devices {
            p.reserve(
                &d.ip,
                if d.source == "Cache ARP" {
                    "Cache ARP"
                } else {
                    "Última descoberta"
                },
            )
        }
        for l in &self.links {
            p.reserve(&l.ip, "Este computador");
            for g in &l.routers {
                p.reserve(g, "Gateway da rede")
            }
        }
        p.reserve(&self.gateway, "Gateway informado");
        p.reserve(&self.ports[i].address, "IP atual da câmera");
        self.picker = p;
    }
    pub(super) fn picker_ui(&mut self, ctx: &egui::Context) {
        let mut close = false;
        let mut use_ip = None;
        let response = egui::Modal::new(egui::Id::new("choose-static-ip")).show(ctx, |ui| {
            let size = ctx.screen_rect().size();
            ui.set_width((size.x - 60.).clamp(280., 756.));
            egui::ScrollArea::vertical()
                .id_salt("picker-body")
                .max_height((size.y - 64.).max(160.))
                .show(ui, |ui| {
                    use_ip = self
                        .picker
                        .show(ui, &mut close, (size.y - 370.).clamp(125., 355.));
                });
        });
        if let Some(ip) = use_ip {
            if self.port == Some(self.picker.port)
                && self.connection() == self.picker.link
                && !self.dhcp
            {
                self.address = ip.to_string();
                self.confirm = false;
            }
            close = true;
        }
        if close || response.should_close() {
            self.picker.close()
        }
    }
}
impl Picker {
    pub(super) fn close(&mut self) {
        self.control.stop();
        *self = Self::default()
    }
    fn reserve(&mut self, ip: &str, reason: &str) {
        if let Some(i) = number(ip) {
            self.known.insert(i, reason.into());
        }
    }
    fn clear(&mut self) {
        self.scan = None;
        self.selected = None;
        self.error.clear()
    }
    fn launch(&mut self) {
        self.clear();
        self.control = Default::default();
        self.control.begin();
        let w = Bridge::new(self.control.clone());
        if w.tx.send(json!({"op":"scan","adapter":self.link.id,"local":self.link.ip,"range":format!("{}-{}",self.start.trim(),self.end.trim()),"progress":true})).is_ok(){self.worker=Some(w)}else{self.error="Falha ao iniciar a busca.".into()}
    }
    fn receive(&mut self) {
        let Some(w) = &self.worker else { return };
        let result = match w.rx.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(_) => Err("A consulta foi interrompida.".to_string()),
            Ok(r) => r.result.map_err(|e| e.message).and_then(|v| {
                serde_json::from_value::<Scan>(v)
                    .map_err(|_| "Resultado de busca inválido.".to_string())
            }),
        };
        self.worker = None;
        match result {
            Ok(s) => self.scan = Some(s),
            Err(e) => self.error = e,
        }
    }
    fn marks(&self, s: &Scan) -> HashMap<u32, (usize, String)> {
        let mut m = HashMap::new();
        for (&ip, text) in &self.known {
            m.insert(ip, (2, text.clone()));
        }
        for d in &s.devices {
            if let Some(ip) = number(&d.ip) {
                if d.source == "Cache ARP" {
                    m.entry(ip).or_insert((2, d.source.clone()));
                } else {
                    m.insert(ip, (1, format!("{}  {}", d.source, d.mac)));
                }
            }
        }
        if let Some((n, b)) = subnet(&self.link) {
            m.insert(n, (2, "Endereço de rede".into()));
            m.insert(b, (2, "Broadcast".into()));
        }
        m
    }
    fn show(&mut self, ui: &mut egui::Ui, close: &mut bool, h: f32) -> Option<Ipv4Addr> {
        self.receive();
        let pending = self.worker.is_some();
        ui.heading("Escolher IP no mapa");
        caption(
            ui,
            &format!(
                "{}  ·  {}  /  {}  ·  Até 1.024 endereços",
                self.link.name, self.link.ip, self.link.mask
            ),
        );
        let mut enter = false;
        ui.add_enabled_ui(!pending, |ui| {
            ui.columns(2, |c| {
                let a = range_field(&mut c[0], "IP inicial", &mut self.start, "192.168.1.1");
                let b = range_field(&mut c[1], "IP final", &mut self.end, "192.168.1.254");
                if a.changed() || b.changed() {
                    self.clear()
                }
                enter = (a.lost_focus() || b.lost_focus()) && ui_key(&c[0]);
            });
        });
        let valid = bounds(&self.link, &self.start, &self.end);
        if pending {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
            let progress = self.control.progress();
            ui.horizontal_wrapped(|ui| {
                ui.spinner();
                ui.label(progress.label());
                if progress.total > 0 {
                    ui.label(format!("{} / {}", progress.done, progress.total));
                }
                if ui.button("Parar busca").clicked() {
                    self.control.stop();
                    self.worker = None;
                    self.clear()
                }
            });
        } else {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        valid.is_ok(),
                        egui::Button::new(if self.scan.is_some() {
                            "Atualizar mapa"
                        } else {
                            "Verificar faixa"
                        }),
                    )
                    .clicked()
                    || enter && valid.is_ok()
                {
                    self.launch()
                }
                if self.scan.is_some() {
                    ui.checkbox(&mut self.only, "Só candidatos");
                }
            });
            if let Err(e) = valid {
                caption(ui, e)
            }
        }
        if !self.error.is_empty() {
            ui.colored_label(Color32::DARK_RED, &self.error);
        }
        let mut complete = false;
        if let (Some(s), Ok((a, b))) = (&self.scan, valid) {
            let m = self.marks(s);
            complete = !s
                .warnings
                .iter()
                .any(|w| w.contains("sem rota") || w.starts_with("Cache ARP:"));
            for warning in &s.warnings {
                ui.colored_label(Color32::DARK_RED, warning);
            }
            if !complete {
                ui.label("Verificação incompleta. Atualize o mapa antes de escolher um IP.");
                self.selected = None;
            }
            let colors = [
                SELECT,
                Color32::from_rgb(83, 96, 112),
                Color32::from_rgb(244, 232, 203),
            ];
            let inks = [DARK_GREEN, Color32::WHITE, Color32::from_rgb(102, 68, 10)];
            let mut counts = [0; 3];
            for ip in a..=b {
                counts[m.get(&ip).map_or(0, |v| v.0)] += 1
            }
            ui.horizontal_wrapped(|ui| {
                for (j, name) in [
                    if complete {
                        "Candidatos"
                    } else {
                        "Inconclusivos"
                    },
                    "Ocupados",
                    "Reservados ou registrados",
                ]
                .iter()
                .enumerate()
                {
                    ui.label(
                        RichText::new(format!(" {} {} ", counts[j], name))
                            .background_color(colors[j])
                            .color(inks[j]),
                    );
                }
            });
            ui.separator();
            egui::ScrollArea::vertical()
                .id_salt("cells")
                .max_height(h)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(4., 4.);
                    let width = ui.available_width() - 12.;
                    let cols = (((width + 4.) / 46.).floor() as usize).clamp(1, 16);
                    let w = ((width + 4.) / cols as f32 - 4.).floor();
                    let mut first = a;
                    while first <= b {
                        let last = (first | 255).min(b);
                        let items = (first..=last)
                            .filter(|ip| !self.only || !m.contains_key(ip))
                            .collect::<Vec<_>>();
                        if !items.is_empty() {
                            ui.strong(format!(
                                "{}x",
                                suggested_end(&Ipv4Addr::from(first).to_string())
                            ));
                            for row in items.chunks(cols) {
                                ui.horizontal(|ui| {
                                    for &ip in row {
                                        let (k, reason) = m
                                            .get(&ip)
                                            .map_or((0, "Sem resposta"), |(k, r)| (*k, r.as_str()));
                                        let chosen = self.selected == Some(ip);
                                        let active = k == 0 && complete;
                                        let button = egui::Button::new(
                                            RichText::new((ip & 255).to_string()).color(
                                                if chosen { Color32::WHITE } else { inks[k] },
                                            ),
                                        )
                                        .fill(if chosen { DARK_GREEN } else { colors[k] })
                                        .stroke(egui::Stroke::NONE)
                                        .sense(if active {
                                            egui::Sense::click()
                                        } else {
                                            egui::Sense::hover()
                                        });
                                        if ui
                                            .add_sized([w, 29.], button)
                                            .on_hover_text(format!(
                                                "{} · {}",
                                                Ipv4Addr::from(ip),
                                                reason
                                            ))
                                            .clicked()
                                            && active
                                        {
                                            self.selected = Some(ip)
                                        }
                                    }
                                });
                            }
                        }
                        first = last + 1;
                    }
                    if counts[0] == 0 {
                        ui.label("Nenhum candidato nesta faixa.");
                    }
                });
        }
        ui.separator();
        caption(ui,"Sem resposta não garante IP livre. Confira as reservas e a faixa DHCP. Apenas o IP será preenchido.");
        let mut result = None;
        ui.horizontal_wrapped(|ui| {
            if let Some(ip) = self.selected {
                ui.strong(Ipv4Addr::from(ip).to_string());
            }
            if primary(ui, "Usar IP", complete && self.selected.is_some()) {
                result = self.selected.map(Ipv4Addr::from)
            }
            if ui.button("Cancelar").clicked() {
                *close = true
            }
        });
        result
    }
}
fn ui_key(ui: &egui::Ui) -> bool {
    ui.input(|i| i.key_pressed(egui::Key::Enter))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn example() -> Picker {
        Picker {
            open: true,
            link: Link {
                ip: "10.0.0.94".into(),
                up: true,
                mask: "255.255.255.0".into(),
                ..Default::default()
            },
            start: "10.0.0.1".into(),
            end: "10.0.0.254".into(),
            scan: Some(Scan {
                devices: vec![],
                warnings: vec![],
            }),
            ..Default::default()
        }
    }
    #[test]
    fn range_limits() {
        let mut l = example().link;
        assert!(bounds(&l, "10.0.0.0", "10.0.0.255").is_ok());
        assert!(bounds(&l, "10.0.0.1", "10.0.1.1").is_err());
        assert!(bounds(&l, "10.0.0.3", "10.0.0.1").is_err());
        l.mask = "255.255.0.0".into();
        assert!(bounds(&l, "10.0.0.0", "10.0.3.255").is_ok());
        assert!(bounds(&l, "10.0.0.0", "10.0.4.0").is_err());
        l.mask = "255.0.255.0".into();
        assert!(subnet(&l).is_none());
        l.mask = "255.255.255.252".into();
        assert_eq!(
            subnet(&l),
            Some((number("10.0.0.92").unwrap(), number("10.0.0.95").unwrap()))
        );
        l.ip = "203.0.113.1".into();
        assert!(subnet(&l).is_none());
    }
    #[test]
    fn occupancy() {
        let mut p = example();
        p.reserve("10.0.0.2", "Inventário");
        p.reserve("10.0.0.94", "Este computador");
        let mut s = p.scan.take().unwrap();
        for (i, source) in [
            (3, "Cache ARP"),
            (4, "SDK"),
            (4, "Cache ARP"),
            (5, "Resposta ICMP"),
        ] {
            s.devices.push(Device {
                ip: format!("10.0.0.{i}"),
                source: source.into(),
                info: Default::default(),
                mac: String::new(),
                web: String::new(),
                onvif: String::new(),
                model: String::new(),
                outside: false,
            });
        }
        let m = p.marks(&s);
        for n in [0, 2, 3, 94, 255] {
            assert_eq!(m[&number(&format!("10.0.0.{n}")).unwrap()].0, 2)
        }
        for n in [4, 5] {
            assert_eq!(m[&number(&format!("10.0.0.{n}")).unwrap()].0, 1)
        }
        assert!(!m.contains_key(&number("10.0.0.6").unwrap()));
    }
    #[test]
    fn cancel_and_invalidate() {
        let mut p = example();
        p.selected = number("10.0.0.6");
        p.clear();
        assert!(p.selected.is_none() && p.scan.is_none());
        let c = p.control.clone();
        p.close();
        assert!(c.stopped() && !p.open);
    }
    #[test]
    fn modal_without_network() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut app = App::with_bridge(Bridge {
            tx,
            rx: std::sync::mpsc::channel().1,
        });
        app.picker = example();
        let ctx = egui::Context::default();
        for (x, y) in [(525., 430.), (1150., 740.)] {
            for _ in 0..3 {
                let out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(x, y),
                        )),
                        ..Default::default()
                    },
                    |ctx| app.picker_ui(ctx),
                );
                assert!(!out.shapes.is_empty());
            }
        }
        assert!(rx.try_recv().is_err());
    }
}
