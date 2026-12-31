use super::*;

#[derive(Debug, PartialEq)]
struct Episode {
    endpoint: String,
    before: Option<usize>,
    first: usize,
    last: usize,
    failures: Vec<usize>,
    recovery: Option<usize>,
}

impl Episode {
    fn status(&self) -> &'static str {
        if self.recovery.is_some() {
            "Retorno observado"
        } else {
            "Sem retorno no período"
        }
    }
}

fn episodes(events: &VecDeque<Event>, filters: &Filters) -> Result<Vec<Episode>, &'static str> {
    // Keep successes and single failures even if the other tabs have filters enabled.
    let filters = Filters {
        recurring: false,
        ..filters.clone()
    };
    let mut out = Vec::new();
    for row in collect(events, &filters)? {
        let mut before = None;
        let mut pending: Option<Episode> = None;
        for &(index, ok) in row.attempts.iter().rev() {
            if ok {
                if let Some(mut episode) = pending.take() {
                    episode.recovery = Some(index);
                    if !filters.unresolved {
                        out.push(episode);
                    }
                }
                before = Some(index);
            } else if let Some(episode) = pending.as_mut() {
                episode.last = index;
                episode.failures.push(index);
            } else {
                pending = Some(Episode {
                    endpoint: row.endpoint.clone(),
                    before,
                    first: index,
                    last: index,
                    failures: vec![index],
                    recovery: None,
                });
            }
        }
        out.extend(pending);
    }
    // Event zero is the latest saved test, including when timestamps coincide.
    out.retain(|ep| ep.failures.len() >= filters.min_failures);
    out.sort_by_key(|ep| {
        (
            std::cmp::Reverse(if filters.longest_first {
                ep.failures.len()
            } else {
                0
            }),
            ep.last,
        )
    });
    Ok(out)
}

fn export_episodes(events: &VecDeque<Event>, rows: &[Episode]) -> String {
    let mut out=String::from("\u{feff}IP;MAC;Série;IP do PC;Serviço e porta;Resposta anterior;Primeira falha;Última falha;Falhas consecutivas;Primeira resposta posterior;Estado no período\r\n");
    let time = |idx: usize| events[idx].when.as_str();
    for ep in rows {
        let e = &events[ep.last];
        let fields = [
            e.target.as_str(),
            &e.mac,
            &e.serial,
            &e.connection.as_ref().unwrap().local.to_string(),
            &ep.endpoint,
            ep.before.map(time).unwrap_or(""),
            time(ep.first),
            time(ep.last),
            &ep.failures.len().to_string(),
            ep.recovery.map(time).unwrap_or(""),
            ep.status(),
        ];
        out.push_str(&fields.map(csv_value).join(";"));
        out.push_str("\r\n");
    }
    out
}

impl Activity {
    pub(in crate::activity::connection_log::report) fn episodes_report(
        &mut self,
        ui: &mut egui::Ui,
    ) -> Option<(String, usize)> {
        let rows = match episodes(&self.events, &self.connections) {
            Ok(rows) => rows,
            Err(err) => {
                ui.colored_label(Color32::DARK_RED, err);
                return None;
            }
        };
        caption(ui,"Cada episódio reúne testes seguidos sem resposta de um serviço com MAC válido. Os horários são das medições. Sem retorno significa que não houve resposta posterior nos testes filtrados.");
        if rows.is_empty() {
            caption(ui, "Nenhum episódio corresponde aos filtros.");
            return None;
        }
        let pending = rows.iter().filter(|ep| ep.recovery.is_none()).count();
        ui.label(format!(
            "Episódios {} · Sem retorno {} · Com retorno {}",
            rows.len(),
            pending,
            rows.len() - pending
        ));
        let save = ui
            .button("Exportar CSV")
            .on_hover_text("Uma linha por episódio de todas as páginas filtradas.")
            .clicked();
        let start = paginate(ui, &mut self.connections.page, rows.len());
        for ep in rows.iter().skip(start).take(PAGE) {
            let e = &self.events[ep.last];
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                ui.strong(&e.target);
                ui.strong(&ep.endpoint);
                ui.colored_label(
                    if ep.recovery.is_some() {
                        DARK_GREEN
                    } else {
                        Color32::DARK_RED
                    },
                    ep.status(),
                );
                ui.label(format!("Falhas seguidas {}", ep.failures.len()));
            });
            ui.horizontal_wrapped(|ui| {
                ui.monospace(&e.mac);
                if !e.serial.is_empty() {
                    ui.label(&e.serial);
                }
                caption(ui, &format!("PC {}", e.connection.as_ref().unwrap().local));
            });
            ui.horizontal_wrapped(|ui| {
                if let Some(i) = ep.before {
                    caption(ui, &format!("Resposta anterior · {}", self.events[i].when));
                } else {
                    caption(ui, "Sem resposta anterior no período");
                }
                if ep.failures.len() == 1 {
                    ui.label(format!("Falha · {}", e.when));
                } else {
                    ui.label(format!("Primeira falha · {}", self.events[ep.first].when));
                    ui.label(format!("Última falha · {}", e.when));
                }
                if let Some(i) = ep.recovery {
                    ui.colored_label(DARK_GREEN, format!("Retorno · {}", self.events[i].when));
                }
            });
            if ep.failures.len() > 1 {
                egui::CollapsingHeader::new("Horários das falhas")
                    .id_salt((
                        "episode_times",
                        &e.target,
                        &e.mac,
                        &ep.endpoint,
                        ep.last,
                        &e.when,
                    ))
                    .show(ui, |ui| {
                        for (i, &index) in ep.failures.iter().enumerate() {
                            ui.label(format!("{} · {}", i + 1, self.events[index].when));
                        }
                    });
            }
        }
        save.then(|| (export_episodes(&self.events, &rows), rows.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::tests::fixture;
    use super::*;

    fn setup(values: &[bool]) -> Activity {
        let mut a = fixture(values.len());
        a.connections.view = View::Episodes;
        a.connections.service = Service::Web;
        for (e, &ok) in a.events.iter_mut().zip(values) {
            e.target = "192.0.2.10".into();
            e.connection.as_mut().unwrap().web = ok;
        }
        a
    }
    #[test]
    fn groups_runs_and_keeps_adjacent_responses() {
        let mut a = setup(&[false, true, true, false, false, true, true, false]);
        a.connections.failed = true;
        a.connections.recurring = true;
        let rows = episodes(&a.events, &a.connections).unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].recovery, None);
        assert_eq!(
            rows[1],
            Episode {
                endpoint: "HTTPS 443".into(),
                before: Some(5),
                first: 4,
                last: 3,
                failures: vec![4, 3],
                recovery: Some(2)
            }
        );
        assert_eq!(rows[2].before, None);
        assert_eq!(rows[2].recovery, Some(6));
        a.connections.unresolved = true;
        assert_eq!(episodes(&a.events, &a.connections).unwrap(), rows[..1]);
    }
    #[test]
    fn response_outside_period_does_not_close_episode() {
        let mut a = setup(&[true, false, true]);
        a.events[0].when = "2024-03-01 00:00:00".into();
        a.connections.to = "29/02/2024".into();
        let rows = episodes(&a.events, &a.connections).unwrap();
        assert_eq!(rows[0].recovery, None);
        a.connections.to = "31/02/2024".into();
        assert!(episodes(&a.events, &a.connections).is_err());
    }
    #[test]
    fn different_ports_and_untested_services() {
        let mut a = setup(&[true, false, false]);
        a.events[0].connection.as_mut().unwrap().web_port = 8443;
        let rows = episodes(&a.events, &a.connections).unwrap();
        assert_eq!(rows[0].recovery, None);
        a.connections.service = Service::Tcp;
        assert!(episodes(&a.events, &a.connections).unwrap().is_empty());
    }
    #[test]
    fn all_responses_and_single_failure() {
        let a = setup(&[true, true]);
        assert!(episodes(&a.events, &a.connections).unwrap().is_empty());
        let a = setup(&[false]);
        let rows = episodes(&a.events, &a.connections).unwrap();
        assert_eq!(
            (rows[0].before, rows[0].failures.len(), rows[0].recovery),
            (None, 1, None)
        );
    }
    #[test]
    fn filtered_csv_and_widths() {
        let mut a = setup(&(0..44).map(|i| i % 2 == 1).collect::<Vec<_>>());
        let rows = episodes(&a.events, &a.connections).unwrap();
        let csv = export_episodes(&a.events, &rows);
        assert_eq!(csv.lines().count(), 23);
        assert!(csv.contains("'=Test;Serial") && !csv.contains("not-in-csv"));
        a.connections.page = 1;
        let ctx = egui::Context::default();
        for width in [320., 780., 410., 1200.] {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 770.),
                )),
                ..Default::default()
            };
            let output = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        assert!(a.connection_report(ui).is_none());
                    });
                });
            });
            assert!(output.shapes.iter().any(|s|matches!(&s.shape,egui::Shape::Text(t) if t.galley.text()=="Exportar CSV" && t.pos.x+t.galley.size().x<=width)));
        }
    }
    #[test]
    fn threshold_and_order_preserve_recovery_and_ties() {
        let mut a = setup(&[
            false, true, false, false, true, false, false, false, true, false, false,
        ]);
        a.connections.min_failures = 2;
        let rows = episodes(&a.events, &a.connections).unwrap();
        assert_eq!(rows.iter().map(|r| r.last).collect::<Vec<_>>(), [2, 5, 9]);
        a.connections.longest_first = true;
        let rows = episodes(&a.events, &a.connections).unwrap();
        assert_eq!(rows.iter().map(|r| r.last).collect::<Vec<_>>(), [5, 2, 9]);
        assert_eq!(rows[0].failures, [7, 6, 5]);
        assert_eq!(rows[0].recovery, Some(4));
        let csv = export_episodes(&a.events, &rows);
        assert_eq!(csv.lines().count(), 4);
        for (line, expected) in csv.lines().skip(1).zip([3, 2, 2]) {
            assert_eq!(
                line.rsplit(';').nth(2).unwrap(),
                csv_value(&expected.to_string())
            );
        }
        a.connections.unresolved = true;
        assert!(episodes(&a.events, &a.connections).unwrap().is_empty());
    }
    #[test]
    fn threshold_counts_only_attempts_of_the_same_service() {
        let mut a = setup(&[false, false, false]);
        a.events[1].connection.as_mut().unwrap().web_port = 8443;
        a.connections.min_failures = 2;
        let rows = episodes(&a.events, &a.connections).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].failures, [2, 0]);
    }
}
