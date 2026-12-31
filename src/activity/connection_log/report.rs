use super::*;
mod devices;
mod outcome;
mod scope;
use outcome::Outcome;
mod trends;
#[derive(Clone, Copy, Default, PartialEq)]
enum View {
    #[default]
    Tests,
    Devices,
    Trends,
    Episodes,
}

const PAGE: usize = 20;
#[derive(Default, Copy, Clone, PartialEq)]
enum Service {
    #[default]
    All,
    Ping,
    Web,
    Rtsp,
    Tcp,
}
impl Service {
    fn label(self) -> &'static str {
        match self {
            Self::All => "Todos os serviços",
            Self::Ping => "Ping",
            Self::Web => "Painel web",
            Self::Rtsp => "RTSP",
            Self::Tcp => "Serviço TCP",
        }
    }
    fn response(self, s: &Sample) -> Option<bool> {
        match self {
            Self::All => Some(!s.attention() && s.ping != Some(false)),
            Self::Ping => s.ping,
            Self::Web => Some(s.web),
            Self::Rtsp => s.rtsp.map(|v| v.1),
            Self::Tcp => s.service.map(|v| v.1),
        }
    }
}
#[derive(Default, Clone, PartialEq)]
pub(in crate::activity) struct Filters {
    device: Option<(String, String)>,
    query: String,
    from: String,
    to: String,
    service: Service,
    failed: bool,
    outcome: Outcome,
    view: View,
    recurring: bool,
    unresolved: bool,
    min_failures: usize,
    longest_first: bool,
    changes: devices::Show,
    page: usize,
}
fn month_days(y: u32, m: u32) -> u32 {
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => 0,
    }
}
fn day(text: &str) -> Result<Option<String>, &'static str> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let bad = "Data inválida. Use DD/MM/AAAA.";
    if text.len() != 10 || !text.is_ascii() || &text[2..3] != "/" || &text[5..6] != "/" {
        return Err(bad);
    }
    let parse = |v: &str| {
        v.parse::<u32>()
            .ok()
            .filter(|_| v.bytes().all(|b| b.is_ascii_digit()))
            .ok_or(bad)
    };
    let (d, m, y) = (parse(&text[..2])?, parse(&text[3..5])?, parse(&text[6..])?);
    let max = month_days(y, m);
    if y == 0 || d == 0 || d > max {
        return Err(bad);
    }
    Ok(Some(format!("{y:04}-{m:02}-{d:02}")))
}
impl Filters {
    fn rows(&self, events: &VecDeque<Event>) -> Result<Vec<usize>, &'static str> {
        let (start, end) = (day(&self.from)?, day(&self.to)?);
        if matches!((&start,&end),(Some(a),Some(b)) if a>b) {
            return Err("A data inicial deve ser anterior ou igual à final.");
        }
        let q = self.query.trim().to_lowercase();
        let mac = q.replace([':', '-', '.'], "");
        let mac_query =
            !mac.is_empty() && !q.contains('.') && mac.bytes().all(|c| c.is_ascii_hexdigit())
                || favorites::normalized_mac(&q).is_some();
        Ok(events
            .iter()
            .enumerate()
            .filter_map(|(i, e)| {
                let s = e.connection.as_ref()?;
                if let Some((mac, serial)) = &self.device {
                    if !scope::matches(e, mac, serial) {
                        return None;
                    }
                }
                let responded = self.service.response(s)?;
                if self.view == View::Tests && !self.outcome.matches(s) {
                    return None;
                }
                if self.failed && responded {
                    return None;
                }
                let date = e.when.get(..10)?;
                if start.as_deref().is_some_and(|a| date < a)
                    || end.as_deref().is_some_and(|b| date > b)
                {
                    return None;
                }
                let matched = q.is_empty()
                    || e.target.contains(&q)
                    || e.serial.to_lowercase().contains(&q)
                    || e.mac.to_lowercase().contains(&q)
                    || (mac_query && e.mac.replace('-', "").to_lowercase().contains(&mac));
                matched.then_some(i)
            })
            .collect())
    }
    fn controls(&mut self, ui: &mut egui::Ui) {
        let before = self.clone();
        self.device_controls(ui);
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.view, View::Tests, "Por teste");
            ui.selectable_value(&mut self.view, View::Devices, "Por equipamento");
            ui.selectable_value(&mut self.view, View::Trends, "Recorrência");
            ui.selectable_value(&mut self.view, View::Episodes, "Episódios");
        });
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .hint_text("IP, MAC ou série")
                    .desired_width(ui.available_width().min(220.)),
            );
            egui::ComboBox::from_id_salt("connection_service")
                .selected_text(self.service.label())
                .width(160.)
                .show_ui(ui, |ui| {
                    for service in [
                        Service::All,
                        Service::Ping,
                        Service::Web,
                        Service::Rtsp,
                        Service::Tcp,
                    ] {
                        ui.selectable_value(&mut self.service, service, service.label());
                    }
                });
            if self.view == View::Episodes {
                ui.checkbox(&mut self.unresolved, "Só sem retorno");
            } else if self.view == View::Trends {
                ui.checkbox(&mut self.recurring, "Só falhas repetidas");
            } else if self.view == View::Devices {
                self.changes.controls(ui);
            } else {
                if ui.checkbox(&mut self.failed, "Só sem resposta").changed()
                    && self.failed
                    && self.outcome == Outcome::Ok
                {
                    self.outcome = Outcome::Any;
                }
                self.outcome.controls(ui);
                if self.outcome == Outcome::Ok {
                    self.failed = false;
                }
            }
        });
        if self.view == View::Episodes {
            ui.horizontal_wrapped(|ui| {
                ui.label("Mínimo de falhas seguidas");
                let mut minimum = self.min_failures.max(1);
                if ui
                    .add(egui::DragValue::new(&mut minimum).range(1..=10000))
                    .changed()
                {
                    self.min_failures = minimum;
                }
                ui.checkbox(&mut self.longest_first, "Mais falhas primeiro");
            });
        }
        ui.horizontal_wrapped(|ui| {
            for (label, text) in [("De", &mut self.from), ("Até", &mut self.to)] {
                ui.label(label);
                ui.add(
                    egui::TextEdit::singleline(text)
                        .hint_text("DD/MM/AAAA")
                        .char_limit(10)
                        .desired_width(112.),
                );
            }
        });
        ui.horizontal_wrapped(|ui| {
            self.period_controls(ui);
        });
        ui.horizontal_wrapped(|ui| {
            if ui.button("Limpar filtros").clicked() {
                *self = Self {
                    view: self.view,
                    ..Default::default()
                };
            }
        });
        if *self != before {
            self.page = 0;
        }
    }
}
fn csv(events: &VecDeque<Event>, indices: &[usize]) -> String {
    let mut text=String::from("\u{feff}Data e hora local;IP do equipamento;MAC;Série;IP do PC;Ping;Tempo (ms);Painel;Porta web;Resposta web;Porta RTSP;Resposta RTSP;Porta TCP;Resposta TCP;Resultado geral;Serviços testados;Serviços sem resposta;Itens sem resposta\r\n");
    for &index in indices {
        let e = &events[index];
        let Some(s) = &e.connection else { continue };
        let ms =
            s.ms.filter(|_| s.ping == Some(true))
                .map(|v| v.to_string())
                .unwrap_or_default();
        let rtsp = s.rtsp.map(|v| v.0.to_string()).unwrap_or_default();
        let tcp = s.service.map(|v| v.0.to_string()).unwrap_or_default();
        let summary = outcome::Summary::new(s);
        let fields = [
            e.when.as_str(),
            &e.target,
            &e.mac,
            &e.serial,
            &s.local.to_string(),
            state(s.ping),
            &ms,
            if s.https { "HTTPS" } else { "HTTP" },
            &s.web_port.to_string(),
            state(Some(s.web)),
            &rtsp,
            state(s.rtsp.map(|v| v.1)),
            &tcp,
            state(s.service.map(|v| v.1)),
            summary.result.label(),
            &summary.tested.to_string(),
            &summary.missing.to_string(),
            &summary.names(s),
        ];
        text.push_str(&fields.map(csv_value).join(";"));
        text.push_str("\r\n");
    }
    text
}
impl Activity {
    pub(in crate::activity) fn connection_report(
        &mut self,
        ui: &mut egui::Ui,
    ) -> Option<(String, usize)> {
        ui.separator();
        if !self.warning.is_empty() {
            ui.colored_label(Color32::DARK_RED, &self.warning);
        }
        if !self.events.iter().any(|e| e.connection.is_some()) {
            ui.strong("Nenhum teste detalhado neste perfil.");
            caption(ui,"Selecione um equipamento em Descoberta e abra Diagnóstico de rede → Testar conexão. Os resumos anteriores à 6.26.0 ficam em Operações.");
            return None;
        }
        self.connections.controls(ui);
        if self.connections.view == View::Episodes {
            return self.episodes_report(ui);
        }
        if self.connections.view == View::Trends {
            return self.trends_report(ui);
        }
        if self.connections.view == View::Devices {
            return self.grouped_report(ui);
        }
        let rows = match self.connections.rows(&self.events) {
            Ok(v) => v,
            Err(e) => {
                ui.colored_label(Color32::DARK_RED, e);
                return None;
            }
        };
        if rows.is_empty() {
            caption(ui, "Nenhum teste corresponde aos filtros.");
            return None;
        }
        let service = self.connections.service;
        let misses = rows
            .iter()
            .filter(|&&i| {
                self.events[i]
                    .connection
                    .as_ref()
                    .and_then(|s| service.response(s))
                    == Some(false)
            })
            .count();
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("{} testes", rows.len()));
            ui.label(format!(
                "{misses} com resposta ausente no filtro de serviço"
            ));
        });
        let export = ui
            .button("Exportar CSV")
            .on_hover_text("Todas as páginas filtradas, com o resultado completo de cada teste.")
            .clicked();
        caption(ui,"O resumo considera o teste inteiro. O ping é separado dos serviços web, RTSP e TCP. Só sem resposta considera o serviço selecionado.");
        let start = paginate(ui, &mut self.connections.page, rows.len());
        for &index in rows.iter().skip(start).take(PAGE) {
            let e = &self.events[index];
            let Some(s) = &e.connection else { continue };
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                ui.strong(&e.target);
                let summary = outcome::Summary::new(s);
                ui.label(summary.text()).on_hover_text(
                    "Resultado de todos os itens testados, inclusive fora do filtro de serviço.",
                );
                ui.label(&e.when);
                ui.monospace(&e.mac);
                if !e.serial.is_empty() {
                    ui.label(&e.serial);
                }
            });
            ui.horizontal_wrapped(|ui| {
                if service == Service::All
                    || service == Service::Ping
                    || self.connections.outcome != Outcome::Any
                {
                    ui.colored_label(
                        if s.ping == Some(false) {
                            NEW_DEVICE
                        } else {
                            SLATE
                        },
                        format!("Ping · {}", s.ping_text()),
                    );
                }
                for ((label, endpoint), kind) in
                    s.services()
                        .into_iter()
                        .zip([Service::Web, Service::Rtsp, Service::Tcp])
                {
                    if self.connections.outcome == Outcome::Any
                        && service != Service::All
                        && service != kind
                    {
                        continue;
                    }
                    if let Some((port, ok)) = endpoint {
                        ui.colored_label(
                            if ok { DARK_GREEN } else { Color32::DARK_RED },
                            format!("{label} {port} · {}", state(Some(ok))),
                        );
                    }
                }
            });
            self.connection_details(ui, index);
        }
        export.then(|| (csv(&self.events, &rows), rows.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    pub(super) fn fixture(n: usize) -> Activity {
        let mut a = Activity::default();
        for i in 0..n {
            let s = Sample {
                local: "192.0.2.5".parse().unwrap(),
                adapter: "not-in-csv".into(),
                https: true,
                web_port: 443,
                web: true,
                rtsp: match i % 3 {
                    0 => None,
                    1 => Some((554, true)),
                    _ => Some((554, false)),
                },
                service: None,
                ping: if i == 0 { Some(false) } else { Some(true) },
                ms: Some(8),
            };
            a.record_event(
                "connectivity",
                format!("192.0.2.{}", i + 10),
                "result",
                "02-00-00-00-AB-01",
                "=Test;Serial",
                false,
                Some(s),
            );
            a.events[0].when = format!("2024-02-29 23:59:{i:02}");
        }
        a
    }
    #[test]
    fn inclusive_dates() {
        assert_eq!(day("29/02/2000").unwrap().unwrap(), "2000-02-29");
        for d in [
            "29/02/1900",
            "29/02/2025",
            "00/01/2024",
            "31/04/2024",
            "11/13/2024",
            "áá/02/2024",
            "12/01/24",
        ] {
            assert!(day(d).is_err());
        }
        let mut a = fixture(2);
        a.events[0].when = "2024-03-01 00:00:00".into();
        let mut f = Filters {
            to: "29/02/2024".into(),
            ..Default::default()
        };
        assert_eq!(f.rows(&a.events).unwrap(), vec![1]);
        f.from = "01/03/2024".into();
        assert!(f.rows(&a.events).is_err());
        f.to.clear();
        assert_eq!(f.rows(&a.events).unwrap(), vec![0]);
    }
    #[test]
    fn service_filter_excludes_untested() {
        let mut a = fixture(3);
        a.record("connectivity", "192.0.2.12".into(), "legacy");
        let mut f = Filters {
            service: Service::Rtsp,
            ..Default::default()
        };
        assert_eq!(f.rows(&a.events).unwrap(), vec![1, 2]);
        f.failed = true;
        assert_eq!(f.rows(&a.events).unwrap(), vec![1]);
        f.service = Service::Tcp;
        assert!(f.rows(&a.events).unwrap().is_empty());
        f.service = Service::Ping;
        assert_eq!(f.rows(&a.events).unwrap(), vec![3]);
        f.service = Service::All;
        assert_eq!(f.rows(&a.events).unwrap(), vec![1, 3]);
    }
    #[test]
    fn all_filtered_pages_export_safely() {
        let a = fixture(26);
        let mut f = Filters::default();
        for q in [
            "02:00:00:00:ab:01",
            "02000000AB01",
            "02-00-00-00-AB-01",
            "serial",
        ] {
            f.query = q.into();
            assert_eq!(f.rows(&a.events).unwrap().len(), 26);
        }
        f.page = 1;
        let text = csv(&a.events, &f.rows(&a.events).unwrap());
        assert_eq!(text.lines().count(), 27);
        assert!(
            text.contains("'=Test;Serial")
                && text.contains("não testado")
                && !text.contains("not-in-csv")
        );
        f.query = "192.0.2.15".into();
        let rows = f.rows(&a.events).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(csv(&a.events, &rows).lines().count(), 2);
    }
    #[test]
    fn layout_without_network() {
        let mut a = fixture(24);
        let ctx = egui::Context::default();
        for w in [320., 750., 1200.] {
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(w, 700.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            assert!(a.connection_report(ui).is_none());
                        });
                    });
                },
            );
            assert!(out.shapes.iter().any(|s|matches!(&s.shape,egui::Shape::Text(t) if t.galley.text()=="Exportar CSV" && t.pos.x+t.galley.size().x<=w)));
        }
    }
}

fn paginate(ui: &mut egui::Ui, page: &mut usize, len: usize) -> usize {
    let pages = len.div_ceil(PAGE);

    *page = (*page).min(pages.saturating_sub(1));
    if pages > 1 {
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(*page > 0, egui::Button::new("Anterior"))
                .clicked()
            {
                *page -= 1;
            }
            ui.label(format!("Página {} de {pages}", *page + 1));
            if ui
                .add_enabled(*page + 1 < pages, egui::Button::new("Próxima"))
                .clicked()
            {
                *page += 1;
            }
        });
    }
    *page * PAGE
}
