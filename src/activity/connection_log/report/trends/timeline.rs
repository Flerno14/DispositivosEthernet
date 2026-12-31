use super::*;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Change {
    First,
    Same,
    Lost,
    Recovered,
}
impl Change {
    fn label(self) -> &'static str {
        match self {
            Self::First => "Primeiro teste do período",
            Self::Same => "Sem mudança",
            Self::Lost => "Perda de resposta",
            Self::Recovered => "Recuperação",
        }
    }
}

struct Point {
    index: usize,
    ok: bool,
    change: Change,
    latency: Option<u64>,
}

fn points(events: &VecDeque<Event>, row: &Row, changes: bool) -> Vec<Point> {
    // Compare before filtering and paging so the reference can be on another page.
    row.attempts
        .iter()
        .enumerate()
        .filter_map(|(pos, &(index, ok))| {
            let change = match row.attempts.get(pos + 1) {
                None => Change::First,
                Some((_, prev)) if *prev == ok => Change::Same,
                Some(_) if ok => Change::Recovered,
                Some(_) => Change::Lost,
            };
            if changes && matches!(change, Change::Same | Change::First) {
                return None;
            }
            let latency = if ok && row.endpoint == "Ping" {
                events[index].connection.as_ref().and_then(|s| s.ms)
            } else {
                None
            };
            Some(Point {
                index,
                ok,
                change,
                latency,
            })
        })
        .collect()
}

fn csv(events: &VecDeque<Event>, row: &Row, data: &[Point]) -> String {
    let mut out=String::from("\u{feff}Data e hora local;IP;MAC;Série;IP do PC;Serviço e porta;Resultado;Mudança;Ping (ms)\r\n");
    for point in data {
        let e = &events[point.index];
        let local = e.connection.as_ref().unwrap().local.to_string();
        let ms = point.latency.map(|v| v.to_string()).unwrap_or_default();
        let fields = [
            e.when.as_str(),
            &e.target,
            &e.mac,
            &e.serial,
            &local,
            &row.endpoint,
            status(point.ok),
            point.change.label(),
            &ms,
        ];
        out.push_str(&fields.map(csv_value).join(";"));
        out.push_str("\r\n");
    }
    out
}

pub(super) fn show(
    ui: &mut egui::Ui,
    events: &VecDeque<Event>,
    row: &Row,
) -> Option<(String, usize)> {
    let latest = &events[row.attempts[0].0];
    let sample = latest.connection.as_ref().unwrap();
    let key = (
        "timeline",
        &latest.mac,
        &latest.serial,
        &latest.target,
        &row.endpoint,
        sample.local,
        &sample.adapter,
    );
    let mut result = None;
    egui::CollapsingHeader::new("Linha do tempo").id_salt(key).show(ui,|ui|{
        let id=ui.make_persistent_id((key,&latest.when,&row.attempts));
        let (mut changes,mut page)=ui.data_mut(|d|d.get_temp::<(bool,usize)>(id)).unwrap_or_default();
        if ui.checkbox(&mut changes,"Só mudanças").changed(){page=0;}
        let data=points(events,row,changes);
        if data.is_empty(){
            caption(ui,"Nenhuma perda ou recuperação observada no período.");
        }else{
            caption(ui,&format!("{} registros · Mais recentes primeiro. Os horários indicam quando cada teste foi feito.",data.len()));
            if ui.button("Exportar linha do tempo").on_hover_text("Todas as páginas deste serviço com o filtro atual.").clicked(){
                result=Some((csv(events,row,&data),data.len()));
            }
            let start=paginate(ui,&mut page,data.len());
            for p in data.iter().skip(start).take(PAGE){
                ui.horizontal_wrapped(|ui|{
                    ui.label(&events[p.index].when);
                    ui.colored_label(if p.ok{DARK_GREEN}else{Color32::DARK_RED},status(p.ok));
                    if let Some(ms)=p.latency{ui.label(format!("{ms} ms"));}
                    if p.change!=Change::Same{ui.strong(p.change.label());}
                });
            }
        }
        ui.data_mut(|d|d.insert_temp(id,(changes,page)));
    });
    result
}

#[cfg(test)]
mod tests {
    use super::super::super::tests::fixture;
    use super::*;
    fn setup(values: &[bool]) -> (Activity, Row) {
        let mut a = fixture(values.len());
        for (e, ok) in a.events.iter_mut().zip(values) {
            e.target = "192.0.2.11".into();
            e.connection.as_mut().unwrap().ping = Some(*ok);
        }
        a.connections.service = Service::Ping;
        let row = collect(&a.events, &a.connections).unwrap().remove(0);
        (a, row)
    }
    #[test]
    fn changes_in_chronological_context() {
        let (a, row) = setup(&[true, true, false, false, true]);
        let all = points(&a.events, &row, false);
        assert_eq!(all.last().unwrap().change, Change::First);
        let filtered = points(&a.events, &row, true);
        assert_eq!(
            filtered
                .iter()
                .map(|p| (p.index, p.change))
                .collect::<Vec<_>>(),
            vec![(1, Change::Recovered), (3, Change::Lost)]
        );
        assert_eq!(filtered[0].latency, Some(8));
        assert_eq!(filtered[1].latency, None);
        let out = csv(&a.events, &row, &filtered);
        assert_eq!(out.lines().count(), 3);
        assert!(out.contains("'=Test;Serial") && !out.contains("not-in-csv"));
    }
    #[test]
    fn first_failure_has_no_assumed_previous_state() {
        let (a, row) = setup(&[false, false]);
        assert!(points(&a.events, &row, true).is_empty());
        assert_eq!(points(&a.events, &row, false)[0].change, Change::Same);
    }
    #[test]
    fn page_boundary_and_complete_export() {
        let mut samples = vec![true; PAGE + 1];
        samples[PAGE] = false;
        let (a, row) = setup(&samples);
        let data = points(&a.events, &row, false);
        assert_eq!(data[PAGE - 1].change, Change::Recovered);
        assert_eq!(csv(&a.events, &row, &data).lines().count(), PAGE + 2);
    }
    #[test]
    fn web_does_not_inherit_ping_latency() {
        let (mut a, _) = setup(&[true, true]);
        a.connections.service = Service::Web;
        let row = collect(&a.events, &a.connections).unwrap().remove(0);
        assert!(points(&a.events, &row, false)
            .iter()
            .all(|p| p.latency.is_none()));
    }

    #[test]
    fn expanded_timeline_fits_window() {
        let (a, row) = setup(&[true, false, true]);
        let ctx = egui::Context::default();
        ctx.memory_mut(|m| m.set_everything_is_visible(true));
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
                    assert!(show(ui, &a.events, &row).is_none());
                });
            });
            for label in [
                "Exportar linha do tempo",
                "Recuperação",
                "Perda de resposta",
            ] {
                assert!(
                    output
                        .shapes
                        .iter()
                        .any(|s| matches!(&s.shape, egui::Shape::Text(t)
                    if t.galley.text() == label && t.pos.x + t.galley.size().x <= width)),
                    "{label} at {width}"
                );
            }
        }
    }
}
