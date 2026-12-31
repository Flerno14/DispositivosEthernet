use super::*;

pub(super) fn matches(e: &Event, mac: &str, serial: &str) -> bool {
    e.mac == mac && !different_serial(&e.serial, serial)
}

impl Activity {
    pub(crate) fn history_key(&self, d: &Device) -> Option<(String, String)> {
        let mac = favorites::normalized_mac(&d.mac).filter(|_| !d.blocked())?;
        let serial = d.detail("serial").trim();
        self.events
            .iter()
            .any(|e| e.connection.is_some() && matches(e, &mac, serial))
            .then(|| (mac, serial.to_owned()))
    }
    pub(crate) fn open_device_connections(&mut self, mac: String, serial: String) {
        self.connections = Filters {
            device: Some((mac, serial)),
            ..Default::default()
        };
        self.connections_tab = true;
        self.clear = false;
    }
}

// Step through local calendar dates, independently of daylight saving offsets.
fn range(today: &str, days: u8) -> Option<(String, String)> {
    let mut year: u32 = today.get(..4)?.parse().ok()?;
    let mut month: u32 = today.get(5..7)?.parse().ok()?;
    let mut date: u32 = today.get(8..10)?.parse().ok()?;
    let end = format!("{date:02}/{month:02}/{year:04}");
    day(&end).ok()??;
    for _ in 1..days {
        if date > 1 {
            date -= 1;
            continue;
        }
        if month == 1 {
            year = year.checked_sub(1)?;
            month = 12;
        } else {
            month -= 1;
        }
        date = month_days(year, month);
    }
    Some((format!("{date:02}/{month:02}/{year:04}"), end))
}

impl Filters {
    pub(super) fn device_controls(&mut self, ui: &mut egui::Ui) {
        let Some((mac, serial)) = &self.device else {
            return;
        };
        let remove = ui
            .horizontal_wrapped(|ui| {
                ui.strong("Equipamento");
                ui.monospace(mac);
                if !serial.is_empty() {
                    ui.label(serial);
                }
                ui.button("Remover filtro de MAC")
                    .on_hover_text("Retira apenas o filtro deste equipamento.")
                    .clicked()
            })
            .inner;
        if remove {
            self.device = None;
        } else {
            caption(
                ui,
                "Inclui IPs anteriores. Sem número de série, a associação usa apenas o MAC.",
            );
        }
    }

    pub(super) fn period_controls(&mut self, ui: &mut egui::Ui) {
        for (label, n) in [("Hoje", 1), ("7 dias", 7), ("30 dias", 30)] {
            if ui
                .button(label)
                .on_hover_text("Inclui a data de hoje no PC.")
                .clicked()
            {
                if let Some((start, end)) = range(&now(), n) {
                    self.from = start;
                    self.to = end;
                }
            }
        }
        if ui.button("Todo o período").clicked() {
            self.from.clear();
            self.to.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::fixture;
    use super::*;

    #[test]
    fn local_dates_include_today_and_cross_calendar_boundaries() {
        for (today, n, start, end) in [
            ("2024-03-01 01:00:00", 7, "24/02/2024", "01/03/2024"),
            ("2025-03-01", 7, "23/02/2025", "01/03/2025"),
            ("2026-01-01", 30, "03/12/2025", "01/01/2026"),
            ("2026-01-02", 1, "02/01/2026", "02/01/2026"),
        ] {
            assert_eq!(range(today, n), Some((start.into(), end.into())));
        }
        assert!(range("2025-02-29", 7).is_none());
    }
    #[test]
    fn matches_prior_ips_and_rejects_conflicting_identity() {
        let mut a = fixture(15);
        let mac = a.events[0].mac.clone();
        a.events[1].serial = "other".into();
        a.events[2].mac = "02-00-00-00-AB-02".into();
        a.events[3].serial.clear();
        a.connections.failed = true;
        a.connections.page = 2;
        a.connections.query = "no match".into();
        a.open_device_connections(mac, "=test;serial".into());
        assert!(a.connections_tab && a.connections.page == 0 && !a.connections.failed);
        for view in [View::Tests, View::Devices, View::Trends, View::Episodes] {
            a.connections.view = view;
            let rows = a.connections.rows(&a.events).unwrap();
            assert_eq!(rows.len(), 13);
            assert!(rows.contains(&14) && rows.contains(&3));
            assert!(!rows.contains(&1) && !rows.contains(&2));
            assert!(!csv(&a.events, &rows).contains("other"));
        }
    }
    #[test]
    fn device_scope_intersects_text_and_period() {
        let mut a = fixture(4);
        a.open_device_connections(a.events[0].mac.clone(), String::new());
        a.connections.query = a.events[2].target.clone();
        assert_eq!(a.connections.rows(&a.events).unwrap(), vec![2]);
        a.connections.from = "01/03/2024".into();
        assert!(a.connections.rows(&a.events).unwrap().is_empty());
    }
    #[test]
    fn controls_fit_small_and_large_windows() {
        let mut a = fixture(4);
        a.open_device_connections(a.events[0].mac.clone(), a.events[0].serial.clone());
        let ctx = egui::Context::default();
        for width in [320., 410., 780., 1200.] {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 900.),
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
            for label in [
                "Remover filtro de MAC",
                "7 dias",
                "30 dias",
                "Todo o período",
                "Exportar CSV",
            ] {
                assert!(output.shapes.iter().any(|s|matches!(&s.shape,egui::Shape::Text(t) if t.galley.text()==label && t.pos.x+t.galley.size().x<=width)),"{label} at {width}");
            }
        }
    }

    #[test]
    fn shortcut_checks_identity_and_navigates_without_network() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut app = App::with_bridge(Bridge {
            tx,
            rx: std::sync::mpsc::channel().1,
        });
        app.activity = fixture(12);
        let mut device: Device = serde_json::from_value(json!({
            "ip":"192.0.2.90","mac":"02:00:00:00:ab:01","source":"SDK","model":"test",
            "web":"http://192.0.2.90/","onvif":"","outside":false,"info":{"serial":"other"}
        }))
        .unwrap();
        assert!(app.activity.history_key(&device).is_none());
        device.info.clear();
        let (mac, serial) = app.activity.history_key(&device).unwrap();
        device
            .info
            .insert("inventory_issue".into(), "conflict".into());
        assert!(app.activity.history_key(&device).is_none());
        app.apply_check_action(crate::network_check::CheckAction::History(mac, serial));
        assert!(app.page == Page::History && app.activity.connections_tab);
        assert_eq!(
            app.activity
                .connections
                .rows(&app.activity.events)
                .unwrap()
                .len(),
            12
        );
        assert!(rx.try_recv().is_err());
    }
}
