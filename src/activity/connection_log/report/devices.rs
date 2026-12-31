use super::*;

#[derive(Default, Clone, Copy, PartialEq)]
pub(super) enum Show {
    #[default]
    All,
    Missing,
    Lost,
    Recovered,
}
impl Show {
    fn label(self) -> &'static str {
        match self {
            Self::All => "Todos os resultados",
            Self::Missing => "Sem resposta recente",
            Self::Lost => "Novas falhas",
            Self::Recovered => "Recuperações",
        }
    }
    pub(super) fn controls(&mut self, ui: &mut egui::Ui) {
        egui::ComboBox::from_id_salt("connection_change")
            .selected_text(self.label())
            .width(185.)
            .show_ui(ui, |ui| {
                for v in [Self::All, Self::Missing, Self::Lost, Self::Recovered] {
                    ui.selectable_value(self, v, v.label());
                }
            });
    }
}
#[derive(Default)]
struct Entry {
    index: usize,
    previous: Option<usize>,
    count: usize,
    missing: bool,
    lost: bool,
    recovered: bool,
    lines: Vec<String>,
}
impl Entry {
    fn evaluate(&mut self, events: &VecDeque<Event>, service: Service) {
        let current = &events[self.index];
        let Some(now) = current.connection.as_ref() else {
            return;
        };
        let previous = self.previous.map(|i| &events[i]);
        let old = previous.and_then(|e| e.connection.as_ref());
        let mut context = false;
        if let (Some(p), Some(s)) = (previous, old) {
            if p.target != current.target {
                context = true;
                self.lines
                    .push(format!("IP · {} → {}", p.target, current.target));
            }
            if s.local != now.local || s.adapter != now.adapter {
                context = true;
                self.lines.push("IP do PC ou interface alterada".into());
            }
        } else {
            self.lines.push("Primeiro teste no período".into());
        }
        for kind in [Service::Ping, Service::Web, Service::Rtsp, Service::Tcp] {
            if service != Service::All && service != kind {
                continue;
            }
            let endpoint = |s: &Sample| -> Option<String> {
                match kind {
                    Service::Web => Some(format!(
                        "{} {}",
                        if s.https { "HTTPS" } else { "HTTP" },
                        s.web_port
                    )),
                    Service::Rtsp => s.rtsp.map(|(p, _)| format!("RTSP {p}")),
                    Service::Tcp => s.service.map(|(p, _)| format!("TCP {p}")),
                    _ => s.ping.map(|_| "Ping".into()),
                }
            };
            let before = old.and_then(endpoint);
            let Some(label) = endpoint(now) else {
                if let Some(b) = before {
                    self.lines.push(format!("{b} · não testado desta vez"));
                }
                continue;
            };
            let Some(ok) = kind.response(now) else {
                continue;
            };
            self.missing |= !ok;
            let status = if kind == Service::Ping && ok {
                now.ping_text()
            } else {
                state(Some(ok)).to_owned()
            };
            let text = match before {
                Some(b) if b != label => format!("{b} → {label} · {status}"),
                None if old.is_some() => format!("{label} · {status} (sem medição anterior)"),
                Some(_) if !context && old.and_then(|s| kind.response(s)) == Some(!ok) => {
                    if ok {
                        self.recovered = true;
                        format!("{label} · voltou a responder")
                    } else {
                        self.lost = true;
                        format!("{label} · deixou de responder")
                    }
                }
                _ => format!("{label} · {status}"),
            };
            self.lines.push(text);
        }
    }
}
fn entries(events: &VecDeque<Event>, filters: &Filters) -> Result<Vec<Entry>, &'static str> {
    let base = Filters {
        failed: false,
        query: String::new(),
        ..filters.clone()
    };
    let mut groups = std::collections::HashMap::new();
    let mut entries = Vec::new();
    for index in base.rows(events)? {
        let e = &events[index];
        let Some(mac) = favorites::normalized_mac(&e.mac) else {
            continue;
        };
        let key = (mac, e.serial.trim().to_ascii_lowercase());
        let i = *groups.entry(key).or_insert_with(|| {
            entries.push(Entry {
                index,
                ..Default::default()
            });
            entries.len() - 1
        });
        let row = &mut entries[i];
        row.count += 1;
        if row.count == 2 {
            row.previous = Some(index);
        }
    }
    let selected = Filters {
        failed: false,
        ..filters.clone()
    }
    .rows(events)?
    .into_iter()
    .collect::<std::collections::HashSet<_>>();
    entries.retain_mut(|row| {
        if !selected.contains(&row.index) {
            return false;
        }
        row.evaluate(events, filters.service);
        match filters.changes {
            Show::All => true,
            Show::Missing => row.missing,
            Show::Lost => row.lost,
            Show::Recovered => row.recovered,
        }
    });
    Ok(entries)
}
fn export(events: &VecDeque<Event>, rows: &[Entry], service: Service) -> String {
    let mut text=String::from("\u{feff}IP;MAC;Série;Serviço;Testes no período;Último teste;Teste anterior;Sem resposta;Nova falha;Recuperação;Detalhes\r\n");
    let yes = |v| if v { "Sim" } else { "Não" };
    for row in rows {
        let e = &events[row.index];
        let fields = [
            e.target.as_str(),
            &e.mac,
            &e.serial,
            service.label(),
            &row.count.to_string(),
            &e.when,
            row.previous.map(|i| events[i].when.as_str()).unwrap_or(""),
            yes(row.missing),
            yes(row.lost),
            yes(row.recovered),
            &row.lines.join(" | "),
        ];
        text.push_str(&fields.map(csv_value).join(";"));
        text.push_str("\r\n");
    }
    text
}
impl Activity {
    pub(super) fn grouped_report(&mut self, ui: &mut egui::Ui) -> Option<(String, usize)> {
        let rows = match entries(&self.events, &self.connections) {
            Ok(rows) => rows,
            Err(message) => {
                ui.colored_label(Color32::DARK_RED, message);
                return None;
            }
        };
        caption(ui,"Últimos dois testes do serviço no período, por MAC e série. O resumo não mede disponibilidade em tempo real.");
        if rows.is_empty() {
            caption(ui, "Nenhum equipamento corresponde aos filtros.");
            return None;
        }
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("{} equipamentos", rows.len()));
            ui.label(format!(
                "Novas falhas · {}",
                rows.iter().filter(|r| r.lost).count()
            ));
            ui.label(format!(
                "Recuperações · {}",
                rows.iter().filter(|r| r.recovered).count()
            ));
        });
        let save = ui
            .button("Exportar CSV")
            .on_hover_text("Uma linha por equipamento filtrado, incluindo as demais páginas.")
            .clicked();
        let pages = rows.len().div_ceil(PAGE);
        let page = &mut self.connections.page;
        *page = (*page).min(pages - 1);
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
        for row in rows.iter().skip(*page * PAGE).take(PAGE) {
            let e = &self.events[row.index];
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                ui.strong(&e.target);
                ui.monospace(&e.mac);
                if e.serial.is_empty() {
                    caption(ui, "Só MAC");
                } else {
                    ui.label(&e.serial);
                }
                if row.lost {
                    ui.colored_label(Color32::DARK_RED, "Nova falha");
                }
                if row.recovered {
                    ui.colored_label(DARK_GREEN, "Recuperação");
                }
                if row.missing && !row.lost {
                    ui.colored_label(NEW_DEVICE, "Resposta ausente");
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("Último · {}", e.when));
                if let Some(i) = row.previous {
                    caption(ui, &format!("Anterior · {}", self.events[i].when));
                }
                caption(ui, &format!("{} testes", row.count));
            });
            for text in &row.lines {
                ui.add(egui::Label::new(text).wrap());
            }
        }
        save.then(|| {
            (
                export(&self.events, &rows, self.connections.service),
                rows.len(),
            )
        })
    }
}

#[cfg(test)]
mod checks {
    use super::super::tests::fixture;
    use super::*;
    #[test]
    fn lost_and_recovered_together() {
        let mut a = fixture(3);
        a.events[1].connection.as_mut().unwrap().web = false;
        a.events[0].target = a.events[1].target.clone();
        let mut filters = Filters::default();
        for option in [Show::Lost, Show::Recovered, Show::Missing] {
            filters.changes = option;
            let rows = entries(&a.events, &filters).unwrap();
            assert_eq!(rows.len(), 1);
            let row = &rows[0];
            assert!(row.lost && row.recovered && row.missing && row.count == 3);
            let csv = export(&a.events, &rows, Service::All);
            assert!(
                csv.contains("voltou a responder")
                    && csv.contains("deixou de responder")
                    && csv.contains("'=Test;Serial")
            );
            assert_eq!(csv.lines().count(), 2);
        }
        filters.service = Service::Web;
        assert!(entries(&a.events, &filters).unwrap().is_empty());
        filters.changes = Show::Recovered;
        assert_eq!(entries(&a.events, &filters).unwrap().len(), 1);
    }
    #[test]
    fn endpoint_change_is_not_a_failure_transition() {
        let mut a = fixture(3);
        let f = Filters {
            service: Service::Rtsp,
            ..Default::default()
        };
        let current = a.events[0].connection.as_mut().unwrap();
        current.rtsp = Some((8554, false));
        let rows = entries(&a.events, &f).unwrap();
        assert!(rows[0].missing && !rows[0].lost && !rows[0].recovered);
        assert!(rows[0].lines.join(" ").contains("554 → RTSP 8554"));
        a.events[0].connection.as_mut().unwrap().rtsp = Some((554, false));
        a.events[0].target = "192.0.2.11".into();
        assert!(entries(&a.events, &f).unwrap()[0].lost);
        a.events[0].connection.as_mut().unwrap().adapter = "changed".into();
        assert!(!entries(&a.events, &f).unwrap()[0].lost);
    }
    #[test]
    fn missing_serial_and_period() {
        let mut a = fixture(3);
        a.events[0].serial.clear();
        a.events[1].serial = "other".into();
        let mut f = Filters::default();
        assert_eq!(entries(&a.events, &f).unwrap().len(), 3);
        a.events[0].when = "2024-03-01 00:00:00".into();
        f.from = "01/03/2024".into();
        let rows = entries(&a.events, &f).unwrap();
        assert_eq!(rows.len(), 1);
        assert!(rows[0].previous.is_none() && !rows[0].lost);
        f.service = Service::Tcp;
        assert!(entries(&a.events, &f).unwrap().is_empty());
    }
    #[test]
    fn latest_filter_and_all_pages() {
        let mut a = fixture(26);
        let mut f = Filters {
            query: "192.0.2.10".into(),
            ..Default::default()
        };
        assert!(entries(&a.events, &f).unwrap().is_empty());
        f.query.clear();
        for (i, e) in a.events.iter_mut().enumerate() {
            e.mac = format!("02-00-00-00-00-{i:02X}");
        }
        let rows = entries(&a.events, &f).unwrap();
        assert_eq!(rows.len(), 26);
        assert_eq!(export(&a.events, &rows, Service::All).lines().count(), 27);
        a.connections.grouped = true;
        let ctx = egui::Context::default();
        for w in [320., 780., 410., 1200.] {
            let result = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(w, 770.),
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
            assert!(result.shapes.iter().any(|s|matches!(&s.shape,egui::Shape::Text(t) if t.galley.text()=="Exportar CSV" && t.pos.x+t.galley.size().x<=w)), "width={w}, labels={:?}",result.shapes.iter().filter_map(|s|match &s.shape{egui::Shape::Text(t)=>Some((t.galley.text(),t.pos)),_=>None}).take(24).collect::<Vec<_>>());
        }
    }
}
