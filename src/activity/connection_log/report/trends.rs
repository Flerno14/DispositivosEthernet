use super::*;
mod episodes;
mod timeline;

#[derive(Default)]
struct Row {
    endpoint: String,
    attempts: Vec<(usize, bool)>, // newest first
    failures: usize,
    current: usize,
    longest: usize,
    last_failure: Option<usize>,
    run: usize,
}
impl Row {
    fn push(&mut self, index: usize, ok: bool) {
        if ok {
            self.run = 0;
        } else {
            self.last_failure.get_or_insert(index);
            self.failures += 1;
            self.run += 1;
            self.longest = self.longest.max(self.run);
            if self.current == self.attempts.len() {
                self.current += 1;
            }
        }
        self.attempts.push((index, ok));
    }
    fn rate(&self) -> String {
        let n = self.attempts.len();
        format!("{:.1}%", 100.0 * (n - self.failures) as f64 / n as f64).replace('.', ",")
    }
}
fn status(ok: bool) -> &'static str {
    if ok {
        "Respondeu"
    } else {
        "Sem resposta"
    }
}

fn collect(events: &VecDeque<Event>, filters: &Filters) -> Result<Vec<Row>, &'static str> {
    let mut groups = std::collections::HashMap::new();
    let mut rows = Vec::new();
    // Include successes even if "Só sem resposta" was checked in Por teste.
    let all = Filters {
        failed: false,
        ..filters.clone()
    };
    for i in all.rows(events)? {
        let e = &events[i];
        let Some(mac) = favorites::normalized_mac(&e.mac) else {
            continue;
        };
        let Some(s) = &e.connection else { continue };
        let [web, rtsp, tcp] = s.services();
        for (kind, (name, result)) in [
            (Service::Ping, ("Ping", s.ping.map(|ok| (0, ok)))),
            (Service::Web, web),
            (Service::Rtsp, rtsp),
            (Service::Tcp, tcp),
        ] {
            if filters.service != Service::All && filters.service != kind {
                continue;
            }
            let Some((port, ok)) = result else { continue };
            let key = (
                mac.clone(),
                e.serial.trim().to_ascii_lowercase(),
                &e.target,
                s.local,
                &s.adapter,
                name,
                port,
            );
            let idx = *groups.entry(key).or_insert_with(|| {
                let endpoint = if kind == Service::Ping {
                    name.into()
                } else {
                    format!("{name} {port}")
                };
                rows.push(Row {
                    endpoint,
                    ..Default::default()
                });
                rows.len() - 1
            });
            rows[idx].push(i, ok);
        }
    }
    if filters.recurring {
        rows.retain(|r| r.failures >= 2);
    }
    rows.sort_by_key(|r| std::cmp::Reverse((r.failures, r.current)));
    Ok(rows)
}
fn export(events: &VecDeque<Event>, rows: &[Row]) -> String {
    let mut text=String::from("\u{feff}IP;MAC;Série;IP do PC;Serviço e porta;Testes;Sem resposta;Taxa de resposta;Falhas consecutivas atuais;Maior sequência de falhas;Última falha;Último teste;Resultado\r\n");
    for row in rows {
        let (idx, ok) = row.attempts[0];
        let e = &events[idx];
        let fields = [
            e.target.as_str(),
            &e.mac,
            &e.serial,
            &e.connection.as_ref().unwrap().local.to_string(),
            &row.endpoint,
            &row.attempts.len().to_string(),
            &row.failures.to_string(),
            &row.rate(),
            &row.current.to_string(),
            &row.longest.to_string(),
            row.last_failure
                .map(|i| events[i].when.as_str())
                .unwrap_or(""),
            &e.when,
            status(ok),
        ];
        text.push_str(&fields.map(csv_value).join(";"));
        text.push_str("\r\n");
    }
    text
}
impl Activity {
    pub(super) fn trends_report(&mut self, ui: &mut egui::Ui) -> Option<(String, usize)> {
        let rows = match collect(&self.events, &self.connections) {
            Ok(v) => v,
            Err(err) => {
                ui.colored_label(Color32::DARK_RED, err);
                return None;
            }
        };
        caption(ui,"Só testes salvos com MAC válido. Falhas repetidas = duas ou mais tentativas sem resposta no período, mesmo intercaladas.");
        if rows.is_empty() {
            caption(ui, "Nenhum serviço corresponde aos filtros.");
            return None;
        }
        ui.label(format!(
            "{} combinações de equipamento, interface e serviço · {} com falhas repetidas",
            rows.len(),
            rows.iter().filter(|r| r.failures >= 2).count()
        ));
        let save = ui
            .button("Exportar CSV")
            .on_hover_text("Inclui todas as páginas filtradas.")
            .clicked();
        let mut detail = None;
        let start = paginate(ui, &mut self.connections.page, rows.len());
        for row in rows.iter().skip(start).take(PAGE) {
            let (i, ok) = row.attempts[0];
            let e = &self.events[i];
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                ui.strong(&e.target);
                ui.strong(&row.endpoint);
                ui.monospace(&e.mac);
                if !e.serial.is_empty() {
                    ui.label(&e.serial);
                }
                caption(ui, &format!("PC {}", e.connection.as_ref().unwrap().local));
            });
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(if ok { DARK_GREEN } else { Color32::DARK_RED }, status(ok));
                ui.label(&e.when);
                ui.strong(format!(
                    "{} de {} sem resposta",
                    row.failures,
                    row.attempts.len()
                ));
                ui.label(format!("{} de respostas", row.rate()));
            });
            if let Some(j) = row.last_failure {
                caption(
                    ui,
                    &format!(
                        "Última falha em {} · Falhas seguidas agora {} · Maior sequência {}",
                        self.events[j].when, row.current, row.longest
                    ),
                );
            }
            ui.horizontal_wrapped(|ui| {
                caption(ui, "Últimos testes →");
                for &(j, up) in row.attempts.iter().take(10).rev() {
                    ui.colored_label(
                        if up { DARK_GREEN } else { Color32::DARK_RED },
                        if up { "✓" } else { "×" },
                    )
                    .on_hover_text(format!(
                        "{} · {}",
                        self.events[j].when,
                        status(up)
                    ));
                }
            });
            if let Some(csv) = timeline::show(ui, &self.events, row) {
                detail = Some(csv);
            }
        }
        detail.or_else(|| save.then(|| (export(&self.events, &rows), rows.len())))
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::fixture;
    use super::*;
    fn web(outcomes: &[bool]) -> Activity {
        let mut a = fixture(outcomes.len());
        a.connections.service = Service::Web;
        for (e, &ok) in a.events.iter_mut().zip(outcomes) {
            e.target = "192.0.2.9".into();
            e.connection.as_mut().unwrap().web = ok;
        }
        a
    }
    #[test]
    fn counts_and_streaks() {
        let mut a = web(&[false, true, false, false, false, true]);
        a.connections.failed = true;
        a.connections.recurring = true;
        let rows = collect(&a.events, &a.connections).unwrap();
        assert_eq!(rows.len(), 1);
        let r = &rows[0];
        assert_eq!(
            (r.current, r.longest, r.failures, r.last_failure),
            (1, 3, 4, Some(0))
        );
        assert_eq!(r.rate(), "33,3%");
        let csv = export(&a.events, &rows);
        assert!(csv.contains("'=Test;Serial") && !csv.contains("not-in-csv"));
        let mut b = web(&[true, false, true, false]);
        b.connections.recurring = true;
        let rows = collect(&b.events, &b.connections).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(
            (rows[0].current, rows[0].longest, rows[0].last_failure),
            (0, 1, Some(1))
        );
    }
    #[test]
    fn separates_endpoints_and_identities() {
        let mut a = web(&[false; 9]);
        a.events[0].serial.clear();
        a.events[1].target = "192.0.2.1".into();
        a.events[2].mac.clear();
        a.events[3].connection.as_mut().unwrap().adapter = "other".into();
        a.events[4].connection.as_mut().unwrap().local = "192.0.2.8".parse().unwrap();
        a.events[5].connection.as_mut().unwrap().https = false;
        a.events[6].connection.as_mut().unwrap().web_port = 4430;
        let rows = collect(&a.events, &a.connections).unwrap();
        assert_eq!(rows.len(), 7);
        assert_eq!(rows[0].failures, 2);
        a.connections.recurring = true;
        assert_eq!(collect(&a.events, &a.connections).unwrap().len(), 1);
    }
    #[test]
    fn only_tested_services_and_period() {
        let mut a = web(&[true; 6]);
        a.connections.service = Service::All;
        let rows = collect(&a.events, &a.connections).unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].endpoint, "RTSP 554");
        assert_eq!(rows[0].attempts.len(), 4);
        a.connections.service = Service::Tcp;
        assert!(collect(&a.events, &a.connections).unwrap().is_empty());
        a.connections.service = Service::Ping;
        a.connections.to = "28/02/2024".into();
        assert!(collect(&a.events, &a.connections).unwrap().is_empty());
    }
    #[test]
    fn pagination_and_widths() {
        let mut a = fixture(26);
        let rows = collect(&a.events, &a.connections).unwrap();
        assert_eq!(export(&a.events, &rows).lines().count(), rows.len() + 1);
        a.connections.view = View::Trends;
        a.connections.page = 1;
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
