use super::*;

#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub(super) enum Outcome {
    #[default]
    Any,
    Ok,
    PingOnly,
    One,
    Multiple,
}

impl Outcome {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Any => "Todos os resultados",
            Self::Ok => "Tudo respondeu",
            Self::PingOnly => "Só o ping falhou",
            Self::One => "1 serviço sem resposta",
            Self::Multiple => "2 ou mais serviços sem resposta",
        }
    }
    pub(super) fn matches(self, s: &Sample) -> bool {
        self == Self::Any || self == Summary::new(s).result
    }
    pub(super) fn controls(&mut self, ui: &mut egui::Ui) {
        egui::ComboBox::from_id_salt("connection_outcome")
            .selected_text(self.label())
            .width(228.)
            .show_ui(ui, |ui| {
                for result in [
                    Self::Any,
                    Self::Ok,
                    Self::PingOnly,
                    Self::One,
                    Self::Multiple,
                ] {
                    ui.selectable_value(self, result, result.label());
                }
            })
            .response
            .on_hover_text(
                "Resultado do teste completo. O ping não entra na contagem de serviços.",
            );
    }
}

pub(super) struct Summary {
    pub(super) result: Outcome,
    pub(super) tested: usize,
    pub(super) missing: usize,
}

impl Summary {
    pub(super) fn new(s: &Sample) -> Self {
        let mut tested = 0;
        let mut missing = 0;
        for (_, endpoint) in s.services() {
            if let Some((_, up)) = endpoint {
                tested += 1;
                if !up {
                    missing += 1;
                }
            }
        }
        let result = match missing {
            0 if s.ping == Some(false) => Outcome::PingOnly,
            0 => Outcome::Ok,
            1 => Outcome::One,
            _ => Outcome::Multiple,
        };
        Self {
            tested,
            missing,
            result,
        }
    }
    pub(super) fn text(&self) -> String {
        if self.missing == 0 {
            self.result.label().into()
        } else {
            format!(
                "Serviços sem resposta · {} de {}",
                self.missing, self.tested
            )
        }
    }
    pub(super) fn names(&self, s: &Sample) -> String {
        let mut names = Vec::new();
        if s.ping == Some(false) {
            names.push("Ping");
        }
        for (name, endpoint) in s.services() {
            if matches!(endpoint, Some((_, false))) {
                names.push(name);
            }
        }
        names.join(" | ")
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::fixture;
    use super::*;

    #[test]
    fn skipped_services_and_ping_are_not_failures() {
        let mut a = fixture(1);
        let s = a.events[0].connection.as_mut().unwrap();
        assert_eq!(Summary::new(s).result, Outcome::PingOnly);
        s.ping = None;
        let summary = Summary::new(s);
        assert_eq!(
            (summary.result, summary.tested, summary.missing),
            (Outcome::Ok, 1, 0)
        );
        assert!(summary.names(s).is_empty());
    }

    #[test]
    fn ping_is_separate_and_csv_includes_protocols() {
        let mut a = fixture(1);
        let s = a.events[0].connection.as_mut().unwrap();
        s.web = false;
        assert_eq!(Summary::new(s).result, Outcome::One);
        s.rtsp = Some((554, true));
        s.service = Some((37777, false));
        let summary = Summary::new(s);
        assert_eq!(
            (summary.result, summary.tested, summary.missing),
            (Outcome::Multiple, 3, 2)
        );
        let text = csv(&a.events, &[0]);
        assert!(text.contains("Ping | HTTPS | Serviço TCP"));
        assert!(text.contains("'=Test;Serial") && !text.contains("not-in-csv"));
    }

    #[test]
    fn specific_service_and_global_result_intersect() {
        let mut a = fixture(3);
        let mut f = Filters {
            service: Service::Web,
            outcome: Outcome::One,
            ..Default::default()
        };
        assert_eq!(f.rows(&a.events).unwrap(), vec![0]);
        f.failed = true;
        assert!(f.rows(&a.events).unwrap().is_empty());
        a.events[0].connection.as_mut().unwrap().web = false;
        f.outcome = Outcome::Multiple;
        assert_eq!(f.rows(&a.events).unwrap(), vec![0]);
        f.query = "absent".into();
        assert!(f.rows(&a.events).unwrap().is_empty());
    }

    #[test]
    fn no_combining_separate_tests_or_leaking_into_other_views() {
        let mut a = fixture(3);
        for e in &mut a.events {
            e.target = "192.0.2.1".into();
        }
        a.events[1].connection.as_mut().unwrap().web = false;
        let mut f = Filters {
            outcome: Outcome::Multiple,
            ..Default::default()
        };
        assert!(f.rows(&a.events).unwrap().is_empty());
        for view in [View::Devices, View::Trends, View::Episodes] {
            f.view = view;
            assert_eq!(f.rows(&a.events).unwrap().len(), 3);
        }
    }

    #[test]
    fn multiple_failures_label_and_export_fit_compact_windows() {
        let mut a = fixture(1);
        let s = a.events[0].connection.as_mut().unwrap();
        s.web = false;
        s.rtsp = Some((554, false));
        a.connections.outcome = Outcome::Multiple;
        let ctx = egui::Context::default();
        for width in [320., 410., 780., 1200.] {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 850.),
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
            for label in ["Exportar CSV", "Serviços sem resposta · 2 de 2"] {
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
